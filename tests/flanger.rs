use bp::division::Division;
use bp::dsp::shaped_feedback;
use bp::face::{Faced, PITCH, View};
use bp::fx::params::bands::{Band, Bands};
use bp::fx::params::{FlangerShape, FlangerStage, FreakSlope, flanger};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::{Document, Row};
use bp::schema::Fields;
use std::f64::consts::TAU;
use support::{BLOCK, SAMPLE_RATE, amplitude, banded, one_band, one_stage};

type Stereo = [Vec<f32>; 2];

const BPM: f64 = 120.0;
const SLOW_HZ: f64 = 0.05;
const MS: f64 = SAMPLE_RATE / 1000.0;
const STILL_MS: f64 = 3.0;
const STILL_DELAY: usize = 144;
const SPREAD_CLICKS: usize = 1000;
const SWEEP_CLICKS: usize = 480;
const SEED: u64 = 0x0f1a_96e5_0000_0001;
const LOOP_SECONDS: f64 = 0.5;
const TONE_SECONDS: f64 = 1.5;
const SETTLED_SECONDS: f64 = 1.0;
const COMB_LOW_HZ: f64 = SAMPLE_RATE / STILL_DELAY as f64;
const COMB_HIGH_HZ: f64 = 24.0 * COMB_LOW_HZ;
const LOOP_ALIKE: f32 = 1e-5;
const DELAY_ALIKE: f64 = 0.02;
const SWEEP_ALIKE: f64 = 0.6;
const READ_ALIKE: f64 = 0.3;
const RATE_SHARE: f64 = 0.02;
const FULL_LOOP: f64 = 0.97;
const LOW_SPLIT_HZ: f64 = 1000.0;
const LOW_HZ: f64 = 200.0;
const HIGH_HZ: f64 = 5000.0;
const GONE_DB: f64 = -40.0;
const KEPT_DB: f64 = 0.5;
const REMOVED: [&str; 3] = ["MODE", "POLARITY", "DRY"];
const REMOVED_KEYS: [&str; 3] = ["mode", "peakPolarity", "dry"];
const OLD_MODES: [&str; 4] = ["standard", "thru-zero", "vintage", "tape"];
const OLD_SHAPES: [&str; 3] = ["triangle", "log", "smoothed"];
const KEPT_KEYS: [&str; 12] = ["shape", "sync", "division", "rateHz", "depth", "centerMs", "spread", "startPhase", "feedback", "feedbackLowCutHz", "feedbackHighCutHz", "width"];

fn db(level: f64) -> f64 {
    20.0 * level.max(1e-12).log10()
}

fn clock(rate: f64, bpm: f64, anchor: f64, done: usize) -> Clock {
    Clock { sample_rate: rate, bpm, beat: Some(Beat { anchor, since: done as i64, frames_per_beat: rate * 60.0 / bpm }) }
}

fn played_from(slot: &Slot, input: &Stereo, rate: f64, bpm: f64, anchor: f64) -> Stereo {
    let mut effect = Effect::new(slot.kind(), rate, BLOCK);
    let [mut left, mut right] = input.clone();
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock(rate, bpm, anchor, done));
        done += n;
    }
    [left, right]
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    played_from(slot, input, SAMPLE_RATE, BPM, 0.0)
}

fn mono(samples: Vec<f32>) -> Stereo {
    [samples.clone(), samples]
}

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE).round() as usize
}

fn clicks(length: usize, every: usize) -> Stereo {
    mono((0..length).map(|frame| if frame % every == 0 { 1.0 } else { 0.0 }).collect())
}

fn click(length: usize) -> Stereo {
    clicks(length, usize::MAX)
}

fn tone(hz: f64, seconds: f64) -> Vec<f32> {
    (0..frames(seconds)).map(|frame| (0.5 * (TAU * hz * frame as f64 / SAMPLE_RATE).sin()) as f32).collect()
}

fn tones(hz: &[f64], seconds: f64) -> Stereo {
    let mut sum = vec![0.0f32; frames(seconds)];
    for one in hz {
        for (total, sample) in sum.iter_mut().zip(tone(*one, seconds)) {
            *total += sample;
        }
    }
    mono(sum)
}

fn noise(seconds: f64, seed: u64, level: f32) -> Vec<f32> {
    let mut state = seed;
    (0..frames(seconds))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            level * ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32
        })
        .collect()
}

fn burst(seconds: f64, on: f64) -> Vec<f32> {
    let mut samples = noise(seconds, SEED, 0.5);
    samples[frames(on)..].fill(0.0);
    samples[0] = 1.0;
    samples
}

fn heard(samples: &[f32], hz: f64) -> f64 {
    amplitude(&samples[frames(SETTLED_SECONDS)..], hz)
}

fn flanger(tweak: impl FnOnce(&mut FlangerStage)) -> Slot {
    let mut stage = FlangerStage::DEFAULT;
    tweak(&mut stage);
    one_stage(stage)
}

fn still(tweak: impl FnOnce(&mut FlangerStage)) -> Slot {
    flanger(|stage| {
        stage.depth = 0.0;
        stage.feedback = 0.0;
        stage.center_ms = STILL_MS;
        tweak(stage);
    })
}

fn swept(tweak: impl FnOnce(&mut FlangerStage)) -> Slot {
    flanger(|stage| {
        stage.feedback = 0.0;
        stage.rate_hz = SLOW_HZ;
        tweak(stage);
    })
}

fn stage_of(slot: &Slot) -> &Bands<FlangerStage> {
    match &slot.params {
        Params::Flanger(bands) => bands,
        other => panic!("wanted a Flanger row, got {other:?}"),
    }
}

fn copy(samples: &[f32], from: usize, to: usize) -> (f64, f64) {
    let window = &samples[from..to.min(samples.len())];
    let weight: f64 = window.iter().map(|x| f64::from(*x)).sum();
    let moment: f64 = window.iter().enumerate().map(|(at, x)| at as f64 * f64::from(*x)).sum();
    (weight, moment / weight)
}

fn delays(samples: &[f32], every: usize) -> Vec<(f64, f64)> {
    (0..samples.len() / every).map(|k| copy(samples, k * every, (k + 1) * every).1).enumerate().map(|(k, delay)| (((k * every) as f64 + delay) / SAMPLE_RATE, delay)).collect()
}

fn first_delay(slot: &Slot, side: usize) -> f64 {
    copy(&played(slot, &click(SPREAD_CLICKS))[side], 0, SPREAD_CLICKS).1
}

fn crossing_rate(path: &[(f64, f64)], centre: f64) -> f64 {
    let mut crossings = Vec::new();
    for pair in path.windows(2) {
        let ((t0, d0), (t1, d1)) = (pair[0], pair[1]);
        let (v0, v1) = (d0 - centre, d1 - centre);
        if (v0 < 0.0) != (v1 < 0.0) {
            crossings.push(t0 + (t1 - t0) * v0 / (v0 - v1));
        }
    }
    let (first, last) = (crossings[0], crossings[crossings.len() - 1]);
    (crossings.len() - 1) as f64 / (2.0 * (last - first))
}

fn smoothed(phase: f64) -> f64 {
    let turned = (phase + 0.25).rem_euclid(1.0);
    let rise = 1.0 - 2.0 * (turned - 0.5).abs();
    2.0 * rise * rise * (3.0 - 2.0 * rise) - 1.0
}

fn sine(phase: f64) -> f64 {
    (TAU * phase).sin()
}

fn lfo(shape: FlangerShape, phase: f64) -> f64 {
    match shape {
        FlangerShape::Sine => sine(phase),
        FlangerShape::Smoothed => smoothed(phase),
    }
}

fn read_at(shape: FlangerShape, centre: f64, swing: f64, phase: f64, rate: f64) -> f64 {
    (0..32).fold(centre, |delay, _| centre + swing * lfo(shape, phase + rate * delay / SAMPLE_RATE))
}

fn read_delay(shape: FlangerShape, centre: f64, swing: f64, phase: f64) -> f64 {
    read_at(shape, centre, swing, phase, SLOW_HZ)
}

fn same_json(slot: &Slot, text: &str) -> bool {
    json::parse(text).is_some_and(|wanted| slot.to_json() == wanted)
}

fn bits_alike(a: &Stereo, b: &Stereo) -> Option<(usize, usize)> {
    (0..2).find_map(|side| a[side].iter().zip(&b[side]).position(|(x, y)| x.to_bits() != y.to_bits()).map(|frame| (side, frame)))
}

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

fn sides(out: &Stereo) -> (f64, f64) {
    let mid: Vec<f32> = out[0].iter().zip(&out[1]).map(|(l, r)| 0.5 * (l + r)).collect();
    let side: Vec<f32> = out[0].iter().zip(&out[1]).map(|(l, r)| 0.5 * (l - r)).collect();
    (rms(&mid), rms(&side))
}

fn model(input: &[f32], feedback: f64, low_cut_hz: f64, high_cut_hz: f64, rate: f64) -> Vec<f32> {
    let gain = shaped_feedback(feedback);
    let high = (-TAU * high_cut_hz.min(0.45 * rate) / rate).exp() as f32;
    let low = (-TAU * low_cut_hz / rate).exp() as f32;
    let mut written = vec![0.0f32; input.len()];
    let (mut toned, mut last, mut cut) = (0.0f32, 0.0f32, 0.0f32);
    input
        .iter()
        .enumerate()
        .map(|(frame, x)| {
            let flange = frame.checked_sub(STILL_DELAY).map_or(0.0, |at| written[at]);
            toned = (1.0 - high) * flange + high * toned;
            cut = toned - last + low * cut;
            last = toned;
            written[frame] = x + gain * cut;
            flange
        })
        .collect()
}

fn manual() -> Json {
    let mut fields = Fields::new();
    Slot::manual(Kind::Flanger, &mut fields);
    fields.into_json()
}

fn stage_manual() -> Vec<(String, String)> {
    let manual = manual();
    let bands = manual.get("bands").and_then(Json::as_array).expect("wanted the Flanger manual to list its bands");
    match bands.get(1).and_then(|band| band.get("flanger")) {
        Some(Json::Object(keys)) => keys.iter().map(|(key, text)| (key.clone(), text.as_str().map(String::from).unwrap_or_else(|| text.write()))).collect(),
        other => panic!("wanted each band's flanger keys in the manual, got {other:?}"),
    }
}

fn opened(text: &str) -> Slot {
    let parsed = json::parse(text).unwrap_or_else(|| panic!("wanted {text} to parse"));
    match Row::from_json(&parsed) {
        Some(Row::Effect(slot)) => slot,
        other => panic!("wanted {text} to open as an effect row, got {other:?}"),
    }
}

fn rack_of(motion: &str) -> Vec<Slot> {
    let row = json::parse(motion).unwrap_or_else(|| panic!("wanted {motion} to parse"));
    let track = Json::Object(vec![(String::from("kind"), Json::from("audio")), (String::from("name"), Json::from("In")), (String::from("rack"), Json::Array(vec![row]))]);
    let document = Json::Object(vec![(String::from("kind"), Json::from("project")), (String::from("bpm"), Json::Number(BPM)), (String::from("tracks"), Json::Array(vec![track]))]);
    match Document::from_json(&document) {
        Some(Document::Project(project)) => project.tracks[0].rack.iter().filter_map(|row| if let Row::Effect(slot) = row { Some(*slot) } else { None }).collect(),
        _ => panic!("wanted the song holding {motion} to open"),
    }
}

fn split(tweak: impl Fn(&mut Bands<FlangerStage>)) -> Slot {
    let stage = FlangerStage { depth: 0.0, feedback: 0.0, center_ms: 1.0, ..FlangerStage::DEFAULT };
    let mut bands = Bands { band_count: 2, crossovers_hz: [LOW_SPLIT_HZ, 4000.0, 10_000.0], ..Bands::DEFAULT };
    bands.bands[0] = Band { stage, ..Band::DEFAULT };
    bands.bands[1] = Band { stage, ..Band::DEFAULT };
    tweak(&mut bands);
    banded(bands)
}

fn split_heard(slot: &Slot) -> (f64, f64) {
    let out = played(slot, &tones(&[LOW_HZ, HIGH_HZ], TONE_SECONDS));
    let dry = tone(LOW_HZ, TONE_SECONDS);
    let unity = heard(&dry, LOW_HZ);
    (db(heard(&out[0], LOW_HZ) / unity), db(heard(&out[0], HIGH_HZ) / unity))
}

#[test]
fn a_new_flanger_row_is_one_band_on_at_full_wet_at_its_defaults() {
    let slot = Slot::new(Kind::Flanger);
    assert_eq!((slot.wet, slot.bypass, slot.times), (1.0, false, 1), "wanted a new Flanger row at full wet, not bypassed, played once");
    let bands = stage_of(&slot);
    assert_eq!((bands.band_count, bands.crossovers_hz, bands.slope), (1, [120.0, 800.0, 5000.0], FreakSlope::Linkwitz), "wanted one band on the 24 slope with crossovers at 120, 800 and 5000 Hz");
    let band = bands.bands[0];
    assert_eq!((band.on, band.solo, band.mute, band.input_db, band.output_db, band.wet), (true, false, false, 0.0, 0.0, 1.0), "wanted the band on, unsoloed, unmuted, at unity in and out and full wet");
    let wanted = FlangerStage { shape: FlangerShape::Smoothed, sync: false, division: Division::Quarter, rate_hz: 0.4, depth: 0.5, center_ms: 3.0, spread: 0.7, start_phase: 0.0, feedback: 0.45, feedback_low_cut_hz: 38.293, feedback_high_cut_hz: 10_000.0, width: 1.0 };
    assert_eq!(band.stage, wanted, "wanted the stage at Smoothed, 0.4 Hz, depth 50%, 3 ms, spread 70%, phase 0, feedback 45%, cuts at 38.293 Hz and 10 kHz and width 100%");
    assert!(same_json(&slot, r#"{"kind":"flanger"}"#), "wanted a new Flanger row saved as its kind alone, got {}", slot.to_json().write());
    assert_eq!(opened(r#"{"kind":"flanger"}"#), slot, "wanted a row saved as its kind alone to open as a new Flanger row");
}

#[test]
fn the_manual_lists_each_flanger_key_with_its_range_and_default() {
    let listed = stage_manual();
    let keys: Vec<&str> = listed.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, KEPT_KEYS, "wanted the manual to list exactly the kept flanger keys");
    let quarter = format!("default {}", Division::Quarter.name());
    let wanted: [(&str, &str); 12] = [
        ("shape", "one of sine, smoothed; default smoothed"),
        ("sync", "true or false, default false"),
        ("division", "one of "),
        ("rateHz", "number 0.05 to 32, default 0.4"),
        ("depth", "number 0 to 1, default 0.5"),
        ("centerMs", "number 0.1 to 15, default 3"),
        ("spread", "number 0 to 1, default 0.7"),
        ("startPhase", "number 0 to 1, default 0"),
        ("feedback", "number -1 to 1, default 0.45"),
        ("feedbackLowCutHz", "number 20 to 500, default 38.293: low cut in the feedback"),
        ("feedbackHighCutHz", "number 1000 to 20000, default 10000: high cut in the feedback"),
        ("width", "number 0 to 1.5, default 1"),
    ];
    for ((key, text), (wanted_key, start)) in listed.iter().zip(wanted) {
        assert_eq!(key, wanted_key, "wanted {wanted_key} in its place in the manual");
        assert!(text.starts_with(start), "wanted the manual's {key} to read {start:?}, got {text:?}");
    }
    let division = &listed[2].1;
    assert!(division.contains(&quarter), "wanted the division listed with its {quarter}, got {division:?}");
    let manual = manual();
    let band_count = manual.get("bandCount").and_then(Json::as_str).unwrap_or_default();
    assert!(band_count.starts_with("whole number 1 to 4, default 1"), "wanted bandCount 1 to 4 at 1, got {band_count:?}");
}

#[test]
fn mode_polarity_and_dry_are_gone_from_the_params_the_manual_and_the_face() {
    let names: Vec<(&str, &str)> = flanger::PARAMS.iter().map(|param| (param.band, param.name)).collect();
    assert_eq!(names.len(), 51, "wanted 9 knobs on each of 4 bands, 3 levels a band and 3 crossovers, got {} params", names.len());
    let stray: Vec<&(&str, &str)> = names.iter().filter(|(_, name)| REMOVED.contains(name)).collect();
    assert!(stray.is_empty(), "wanted MODE, POLARITY and DRY gone from the flanger's params, got {stray:?}");
    let paths: Vec<String> = Kind::Flanger.knobs().iter().map(|knob| knob.path.clone()).collect();
    let stray_paths: Vec<&String> = paths.iter().filter(|path| REMOVED_KEYS.iter().any(|key| path.split(['/', '.']).any(|part| part == *key))).collect();
    assert!(stray_paths.is_empty(), "wanted no lane path for mode, peakPolarity or dry, got {stray_paths:?}");
    let listed = stage_manual();
    let stray_keys: Vec<&String> = listed.iter().map(|(key, _)| key).filter(|key| REMOVED_KEYS.contains(&key.as_str())).collect();
    assert!(stray_keys.is_empty(), "wanted mode, peakPolarity and dry gone from the manual, got {stray_keys:?}");
    let lanes = manual().get("lanes").and_then(Json::as_str).map(String::from).unwrap_or_default();
    for key in REMOVED_KEYS {
        assert!(!lanes.split([' ', ',', '/', '.', '(']).any(|word| word == key), "wanted the manual's lanes to name no {key}, got {lanes}");
    }
    let mut slot = Slot::new(Kind::Flanger);
    for band in ["FLANGER 1", "FLANGER 2", "FLANGER 3", "FLANGER 4"] {
        for name in REMOVED {
            assert_eq!(slot.assign(band, name, 1.0), None, "wanted no {band} {name} control on the face");
            assert_eq!(slot.automatable_of(band, name), None, "wanted no {band} {name} lane on the face");
            assert!(!slot.params.automatable(band, name), "wanted {band} {name} refused as a lane target");
        }
    }
    assert_eq!(FlangerShape::KEYS, ["sine", "smoothed"], "wanted SHAPE to keep Sine and Smoothed alone");
}

#[test]
fn each_band_view_holds_the_kept_controls_with_the_loop_cuts_beside_amount() {
    let slot = Slot { params: Params::Flanger(Bands { band_count: 4, ..Bands::DEFAULT }), ..Slot::new(Kind::Flanger) };
    let bands = ["FLANGER 1", "FLANGER 2", "FLANGER 3", "FLANGER 4"];
    let levels = ["BAND 1", "BAND 2", "BAND 3", "BAND 4"];
    for (page, (band, level)) in bands.into_iter().zip(levels).enumerate() {
        let named: Vec<(&str, &str)> = (page * 20..(page + 1) * 20).filter_map(|cell| slot.setting_of(cell)).map(|(band, name, _)| (band, name)).collect();
        let knobs = ["DIVISION", "RATE", "SYNC", "PHASE", "SHAPE", "SPREAD", "WIDTH", "CENTER", "DEPTH", "FEEDBACK", "FEEDBACK LOW CUT", "FEEDBACK HIGH CUT"];
        let wanted: Vec<(&str, &str)> = [("BANDS", "SLOPE")].into_iter().chain(knobs.iter().map(|name| (band, *name))).chain([(level, "WET")]).collect();
        assert_eq!(named, wanted, "wanted {band}'s view to hold the slope, the kept knobs and its band's WET");
        let view = View { page, tray: None };
        let rect = |name: &str| slot.automated_rect(band, name, view).unwrap_or_else(|| panic!("wanted {band} {name} drawn on its view"));
        let (amount, low, high) = (rect("FEEDBACK"), rect("FEEDBACK LOW CUT"), rect("FEEDBACK HIGH CUT"));
        assert!(amount.y == low.y && low.y == high.y && low.x == amount.x + 2 * PITCH && high.x == low.x + 2 * PITCH, "wanted LOW CUT and HIGH CUT in AMOUNT's row two cells apart after it, got {amount:?}, {low:?}, {high:?}");
        let wet = slot.automated_rect(level, "WET", view).unwrap_or_else(|| panic!("wanted {level} WET drawn on {band}'s view"));
        assert!(wet.y > amount.y, "wanted WET in the MIX row under FEEDBACK, got {wet:?} against {amount:?}");
    }
    assert_eq!(slot.setting_of(80), None, "wanted four views of 20 cells and nothing after them");
}

#[test]
fn old_flanger_keys_open_as_the_standard_flanger_and_save_without_them() {
    for mode in OLD_MODES {
        for shape in OLD_SHAPES {
            let text = format!(r#"{{"kind":"flanger","bands":[{{"flanger":{{"mode":"{mode}","peakPolarity":true,"dry":0.6,"shape":"{shape}"}}}}]}}"#);
            let slot = opened(&text);
            assert_eq!(stage_of(&slot).bands[0].stage, FlangerStage::DEFAULT, "wanted {text} to open as the default Standard flanger");
            assert!(same_json(&slot, r#"{"kind":"flanger"}"#), "wanted {text} saved without its old keys, got {}", slot.to_json().write());
        }
    }
    let sine = opened(r#"{"kind":"flanger","bands":[{"flanger":{"mode":"tape","shape":"sine"}}]}"#);
    assert_eq!(stage_of(&sine).bands[0].stage.shape, FlangerShape::Sine, "wanted SHAPE Sine kept beside an old mode");
}

#[test]
fn the_loop_is_a_high_cut_one_pole_into_a_low_cut_dc_block_at_their_values() {
    let input = burst(LOOP_SECONDS, 0.05);
    for (low, high) in [(38.293, 10_000.0), (20.0, 1000.0), (200.0, 3000.0), (500.0, 20_000.0)] {
        for feedback in [0.9, -0.6, 1.0] {
            let slot = still(|stage| {
                stage.feedback = feedback;
                stage.feedback_low_cut_hz = low;
                stage.feedback_high_cut_hz = high;
            });
            let out = played(&slot, &mono(input.clone()));
            let wanted = model(&input, feedback, low, high, SAMPLE_RATE);
            let worst = out[0].iter().zip(&wanted).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
            assert!(worst < LOOP_ALIKE, "at LOW CUT {low} Hz, HIGH CUT {high} Hz and feedback {feedback} the flanger strayed {worst} from a 3 ms line looped through a one-pole low-pass at HIGH CUT into a DC block at LOW CUT");
        }
    }
    let written = opened(r#"{"kind":"flanger","bands":[{"flanger":{"feedbackLowCutHz":38.293,"feedbackHighCutHz":10000}}]}"#);
    assert_eq!(written, Slot::new(Kind::Flanger), "wanted cuts written at 38.293 Hz and 10 kHz to be the default row");
}

#[test]
fn with_no_feedback_the_loop_cuts_change_nothing() {
    let input = mono(burst(LOOP_SECONDS, 0.05));
    let plain = played(&flanger(|stage| stage.feedback = 0.0), &input);
    for (low, high) in [(20.0, 1000.0), (500.0, 20_000.0), (120.0, 2500.0)] {
        let cut = played(&flanger(|stage| (stage.feedback, stage.feedback_low_cut_hz, stage.feedback_high_cut_hz) = (0.0, low, high)), &input);
        assert_eq!(bits_alike(&plain, &cut), None, "wanted LOW CUT {low} Hz and HIGH CUT {high} Hz to leave a flanger with no feedback bit for bit as it was");
    }
}

#[test]
fn a_lower_high_cut_darkens_the_repeats() {
    let input = mono(tone(COMB_HIGH_HZ, TONE_SECONDS));
    let levels: Vec<(f64, f64)> = [20_000.0, 10_000.0, 4000.0, 1000.0].into_iter().map(|high| (high, db(heard(&played(&still(|stage| (stage.feedback, stage.feedback_high_cut_hz) = (0.8, high)), &input)[0], COMB_HIGH_HZ) / 0.5))).collect();
    assert!(levels.windows(2).all(|pair| pair[1].1 < pair[0].1 - 0.5), "wanted an {COMB_HIGH_HZ:.0} Hz tone on a comb peak to fall as HIGH CUT falls, got {levels:?} (HIGH CUT Hz, dB)");
    let drop = levels[1].1 - levels[3].1;
    assert!(drop > 6.0, "wanted HIGH CUT at 1 kHz to take the {COMB_HIGH_HZ:.0} Hz repeats down more than 6 dB from 10 kHz, got {drop:.1} dB in {levels:?}");
}

#[test]
fn a_higher_low_cut_thins_the_repeats_and_leaves_the_highs() {
    let level = |hz: f64, low: f64| db(heard(&played(&still(|stage| (stage.feedback, stage.feedback_low_cut_hz) = (0.8, low)), &mono(tone(hz, TONE_SECONDS)))[0], hz) / 0.5);
    let lows: Vec<(f64, f64)> = [20.0, 38.293, 100.0, 500.0].into_iter().map(|low| (low, level(COMB_LOW_HZ, low))).collect();
    assert!(lows.windows(2).all(|pair| pair[1].1 < pair[0].1), "wanted a {COMB_LOW_HZ:.1} Hz tone on the first comb peak to fall as LOW CUT rises, got {lows:?} (LOW CUT Hz, dB)");
    let thinned = lows[1].1 - lows[3].1;
    assert!(thinned > 6.0, "wanted LOW CUT at 500 Hz to take the {COMB_LOW_HZ:.1} Hz repeats down more than 6 dB from 38.293 Hz, got {thinned:.1} dB");
    let highs = (level(COMB_HIGH_HZ, 38.293), level(COMB_HIGH_HZ, 500.0));
    assert!((highs.0 - highs.1).abs() < 1.5, "wanted the {COMB_HIGH_HZ:.0} Hz repeats within 1.5 dB as LOW CUT goes from 38.293 to 500 Hz, got {:.2} and {:.2} dB", highs.0, highs.1);
}

#[test]
fn the_high_cut_is_held_under_nine_twentieths_of_the_sample_rate() {
    let rate = 44_100.0;
    let input = mono(burst(LOOP_SECONDS, 0.05));
    let at = |high: f64, rate: f64| played_from(&flanger(|stage| (stage.feedback, stage.feedback_high_cut_hz) = (0.9, high)), &input, rate, BPM, 0.0);
    let held = 0.45 * rate;
    assert_eq!(bits_alike(&at(20_000.0, rate), &at(held, rate)), None, "wanted HIGH CUT 20 kHz at 44.1 kHz held at {held} Hz, bit for bit");
    assert!(bits_alike(&at(19_000.0, rate), &at(held, rate)).is_some(), "wanted HIGH CUT 19 kHz at 44.1 kHz heard apart from {held} Hz");
    assert!(bits_alike(&at(20_000.0, SAMPLE_RATE), &at(held, SAMPLE_RATE)).is_some(), "wanted HIGH CUT 20 kHz at 48 kHz, under its {} Hz guard, heard apart from {held} Hz", 0.45 * SAMPLE_RATE);
}

#[test]
fn the_loop_cuts_keep_to_their_ranges_and_full_feedback_dies_away_either_way() {
    let clamped = opened(r#"{"kind":"flanger","bands":[{"flanger":{"feedbackLowCutHz":2000,"feedbackHighCutHz":50000}}]}"#);
    let stage = stage_of(&clamped).bands[0].stage;
    assert_eq!((stage.feedback_low_cut_hz, stage.feedback_high_cut_hz), (500.0, 20_000.0), "wanted cuts written past their tops held at 500 Hz and 20 kHz");
    let floored = opened(r#"{"kind":"flanger","bands":[{"flanger":{"feedbackLowCutHz":5,"feedbackHighCutHz":100}}]}"#);
    let stage = stage_of(&floored).bands[0].stage;
    assert_eq!((stage.feedback_low_cut_hz, stage.feedback_high_cut_hz), (20.0, 1000.0), "wanted cuts written under their floors held at 20 Hz and 1 kHz");
    let seconds = 3.0;
    let window = frames(0.1);
    for feedback in [1.0, -1.0] {
        for depth in [0.0, 0.5] {
            let slot = flanger(|stage| (stage.feedback, stage.depth, stage.feedback_low_cut_hz, stage.feedback_high_cut_hz) = (feedback, depth, 500.0, 20_000.0));
            let out = played(&slot, &click(frames(seconds)));
            let first = rms(&out[0][..window]);
            let last = rms(&out[0][out[0].len() - window..]);
            assert!(last < 1e-3 * first, "wanted a click through feedback {feedback} at depth {depth} with LOW CUT 500 Hz and HIGH CUT 20 kHz to die away, got {:.1} dB in the last 0.1 s against the first", db(last / first));
        }
    }
}

#[test]
fn center_sets_the_delay_with_no_sweep() {
    for centre in [0.1, 1.0, 2.51, 3.0, 7.77, 15.0] {
        let out = played(&still(|stage| stage.center_ms = centre), &click(SPREAD_CLICKS));
        let (weight, delay) = copy(&out[0], 0, SPREAD_CLICKS);
        let wanted = centre * MS;
        assert!((delay - wanted).abs() < DELAY_ALIKE && (weight - 1.0).abs() < 1e-4, "wanted CENTER {centre} ms to place one whole copy {wanted:.2} samples late, got a copy of weight {weight:.5} at {delay:.3}");
    }
}

#[test]
fn depth_swings_the_delay_up_to_four_ms_either_side_of_center() {
    for (centre, depth, swing) in [(6.0, 0.0, 0.0), (6.0, 0.25, 48.0), (6.0, 0.5, 96.0), (6.0, 1.0, 192.0), (15.0, 1.0, 192.0), (2.0, 1.0, 94.5)] {
        let slot = swept(|stage| (stage.center_ms, stage.depth, stage.rate_hz) = (centre, depth, 1.0));
        let path = delays(&played(&slot, &clicks(frames(2.0), SPREAD_CLICKS))[0], SPREAD_CLICKS);
        let lowest = path.iter().map(|(_, delay)| *delay).fold(f64::INFINITY, f64::min);
        let highest = path.iter().map(|(_, delay)| *delay).fold(f64::NEG_INFINITY, f64::max);
        let (low, high) = (centre * MS - swing, centre * MS + swing);
        assert!((lowest - low).abs() < SWEEP_ALIKE && (highest - high).abs() < SWEEP_ALIKE, "wanted CENTER {centre} ms at DEPTH {depth} to sweep the delay from {low:.1} to {high:.1} samples, got {lowest:.2} to {highest:.2}");
    }
}

#[test]
fn feedback_repeats_the_copy_louder_as_it_rises_and_flips_it_when_negative() {
    let high = (-TAU * 10_000.0 / SAMPLE_RATE).exp();
    let repeat = |feedback: f64, nth: usize| -> f64 {
        let out = played(&still(|stage| stage.feedback = feedback), &click(SPREAD_CLICKS));
        let window = &out[0][nth * STILL_DELAY - STILL_DELAY / 2..nth * STILL_DELAY + STILL_DELAY / 2];
        window.iter().map(|x| f64::from(*x)).fold(0.0, |peak: f64, x| if x.abs() > peak.abs() { x } else { peak })
    };
    let rising: Vec<(f64, f64)> = [0.0, 0.25, 0.45, 0.75, 1.0].into_iter().map(|feedback| (feedback, repeat(feedback, 2))).collect();
    assert!(rising[0].1.abs() < 1e-12, "wanted no repeat with no feedback, got a peak of {}", rising[0].1);
    assert!(rising.windows(2).all(|pair| pair[1].1 > pair[0].1), "wanted the second copy louder at each step of FEEDBACK, got {rising:?} (feedback, peak)");
    let full = rising[4].1 / (1.0 - high);
    assert!((full - FULL_LOOP).abs() < 0.005, "wanted full feedback to repeat the copy at {FULL_LOOP} through the loop's 10 kHz one-pole, got {full:.4}");
    for feedback in [0.25, 0.45, 1.0] {
        let (up, down) = (repeat(feedback, 2), repeat(-feedback, 2));
        assert!(down < 0.0 && (up + down).abs() < 1e-6, "wanted FEEDBACK -{feedback} to flip the second copy of +{feedback}, got {down:.6} against {up:.6}");
        let third = repeat(-feedback, 3);
        assert!(third > 0.0, "wanted the third copy at FEEDBACK -{feedback} flipped twice back upright, got {third:.6}");
    }
}

#[test]
fn rate_sets_how_fast_the_delay_sweeps() {
    for rate in [0.5, 1.0, 2.0, 4.0] {
        let slot = swept(|stage| (stage.center_ms, stage.rate_hz) = (6.0, rate));
        let path = delays(&played(&slot, &clicks(frames(4.0), SWEEP_CLICKS))[0], SWEEP_CLICKS);
        let got = crossing_rate(&path, 6.0 * MS);
        assert!((got / rate - 1.0).abs() < RATE_SHARE, "wanted RATE {rate} Hz to sweep the delay round {rate} times a second, got {got:.3}");
    }
}

#[test]
fn sync_locks_the_sweep_to_the_tempo_and_ignores_rate() {
    let rate_at = |sync: bool, division: Division, bpm: f64| {
        let slot = swept(|stage| (stage.center_ms, stage.rate_hz, stage.sync, stage.division) = (6.0, if sync { 7.0 } else { 1.0 }, sync, division));
        let out = played_from(&slot, &clicks(frames(4.0), SWEEP_CLICKS), SAMPLE_RATE, bpm, 0.0);
        crossing_rate(&delays(&out[0], SWEEP_CLICKS), 6.0 * MS)
    };
    for (sync, division, bpm, wanted) in [(true, Division::Quarter, 120.0, 2.0), (true, Division::Quarter, 90.0, 1.5), (true, Division::Half, 120.0, 1.0), (true, Division::Eighth, 60.0, 2.0), (false, Division::Quarter, 90.0, 1.0), (false, Division::Eighth, 120.0, 1.0)] {
        let got = rate_at(sync, division, bpm);
        assert!((got / wanted - 1.0).abs() < RATE_SHARE, "wanted SYNC {sync} on {} at {bpm} BPM to sweep {wanted} times a second, got {got:.3}", division.name());
    }
    for anchor in [0.0, 1.25, 2.5, 3.75, 7.125] {
        let slot = swept(|stage| (stage.center_ms, stage.depth, stage.sync, stage.division) = (6.0, 1.0, true, Division::Quarter));
        let out = played_from(&slot, &click(SPREAD_CLICKS), SAMPLE_RATE, BPM, anchor);
        let delay = copy(&out[0], 0, SPREAD_CLICKS).1;
        let wanted = read_at(FlangerShape::Smoothed, 6.0 * MS, 192.0, anchor, BPM / 60.0);
        assert!((delay - wanted).abs() < READ_ALIKE, "wanted a quarter-synced sweep started at beat {anchor} to read {wanted:.2} samples, its place on the beat grid, got {delay:.2}");
    }
}

#[test]
fn phase_sets_where_the_sweep_starts() {
    for phase in [0.0, 0.25, 0.5, 0.75] {
        let slot = swept(|stage| (stage.center_ms, stage.depth, stage.start_phase) = (6.0, 1.0, phase));
        let got = first_delay(&slot, 0);
        let wanted = read_delay(FlangerShape::Smoothed, 6.0 * MS, 192.0, phase);
        assert!((got - wanted).abs() < READ_ALIKE, "wanted PHASE {phase} to start the delay at {wanted:.2} samples, got {got:.2}");
    }
}

#[test]
fn sine_and_smoothed_sweep_through_the_same_turns_by_different_curves() {
    for phase in [0.0625, 0.125, 0.1875, 0.4, 0.9] {
        let got = [FlangerShape::Sine, FlangerShape::Smoothed].map(|shape| first_delay(&swept(|stage| (stage.shape, stage.center_ms, stage.depth, stage.start_phase) = (shape, 6.0, 1.0, phase)), 0));
        let wanted = [FlangerShape::Sine, FlangerShape::Smoothed].map(|shape| read_delay(shape, 6.0 * MS, 192.0, phase));
        assert!((got[0] - wanted[0]).abs() < READ_ALIKE && (got[1] - wanted[1]).abs() < READ_ALIKE, "at phase {phase} wanted Sine at {:.2} and Smoothed at {:.2} samples, got {:.2} and {:.2}", wanted[0], wanted[1], got[0], got[1]);
    }
    let apart = [FlangerShape::Sine, FlangerShape::Smoothed].map(|shape| first_delay(&swept(|stage| (stage.shape, stage.center_ms, stage.depth, stage.start_phase) = (shape, 6.0, 1.0, 0.125)), 0));
    assert!(apart[0] - apart[1] > 3.0, "wanted Sine more than 3 samples past Smoothed an eighth of a turn in, got {:.2} against {:.2}", apart[0], apart[1]);
}

#[test]
fn spread_offsets_the_right_sweep_from_the_left() {
    for (spread, lfo) in [(0.0, 1.0), (0.5, 0.0), (1.0, -1.0), (0.7, smoothed(0.6))] {
        let slot = swept(|stage| (stage.center_ms, stage.depth, stage.start_phase, stage.spread) = (6.0, 1.0, 0.25, spread));
        let (left, right) = (first_delay(&slot, 0), first_delay(&slot, 1));
        let wanted = 6.0 * MS + 192.0 * lfo;
        assert!((left - (6.0 * MS + 192.0)).abs() < READ_ALIKE && (right - wanted).abs() < 1.0, "wanted SPREAD {spread} to read the left at {:.1} and the right at {wanted:.1} samples, got {left:.2} and {right:.2}", 6.0 * MS + 192.0);
    }
    let input = mono(noise(1.0, SEED, 0.5));
    let joined = played(&flanger(|stage| stage.spread = 0.0), &input);
    assert_eq!(joined[0].iter().zip(&joined[1]).position(|(l, r)| l.to_bits() != r.to_bits()), None, "wanted SPREAD 0 to play a mono input back mono, bit for bit");
    let parted = played(&flanger(|stage| stage.rate_hz = 2.0), &input);
    let (mid, side) = sides(&parted);
    assert!(side > 0.1 * mid, "wanted the default SPREAD of 70% to part the sides of a mono input, got side {:.1} dB under mid", db(mid / side));
}

#[test]
fn width_sets_how_wide_the_wet_plays() {
    let input = mono(noise(1.0, SEED, 0.5));
    let at = |width: f64| played(&flanger(|stage| (stage.width, stage.spread, stage.rate_hz) = (width, 1.0, 2.0)), &input);
    let narrow = at(0.0);
    assert_eq!(narrow[0].iter().zip(&narrow[1]).position(|(l, r)| l.to_bits() != r.to_bits()), None, "wanted WIDTH 0 to play the wet mono, bit for bit");
    let ((mid, side), (wide_mid, wide_side)) = (sides(&at(1.0)), sides(&at(1.5)));
    assert!(side > 0.1 * mid, "wanted WIDTH 100% at SPREAD 100% to play wide, got side {side:.4} against mid {mid:.4}");
    assert!((wide_side / side - 1.5).abs() < 1e-3 && (wide_mid / mid - 1.0).abs() < 1e-4, "wanted WIDTH 150% to lift the sides by half and keep the middle, got sides x{:.5} and middle x{:.5}", wide_side / side, wide_mid / mid);
}

#[test]
fn wet_zero_on_the_row_or_its_band_passes_the_input_bit_for_bit() {
    let input = [noise(1.0, SEED, 0.7), noise(1.0, SEED ^ 0xff, 0.7)];
    let wild = |stage: &mut FlangerStage| (stage.feedback, stage.depth, stage.rate_hz, stage.width, stage.center_ms) = (-1.0, 1.0, 7.0, 1.5, 0.4);
    for slot in [Slot { wet: 0.0, ..Slot::new(Kind::Flanger) }, Slot { wet: 0.0, ..flanger(wild) }, one_band(Band { wet: 0.0, stage: FlangerStage::DEFAULT, ..Band::DEFAULT }), one_band(Band { wet: 0.0, stage: { let mut stage = FlangerStage::DEFAULT; wild(&mut stage); stage }, ..Band::DEFAULT })] {
        assert_eq!(bits_alike(&played(&slot, &input), &input), None, "wanted a flanger at row wet {} and band wet {} to pass its input bit for bit", slot.wet, stage_of(&slot).bands[0].wet);
    }
}

#[test]
fn half_wet_notches_where_the_copy_is_half_a_cycle_late_and_full_wet_does_not() {
    for (wet, notched) in [(0.5, true), (1.0, false)] {
        let slot = Slot { wet, ..still(|stage| stage.center_ms = 1.0) };
        for (hz, dip) in [(500.0, true), (1000.0, false), (1500.0, true), (2000.0, false)] {
            let level = db(heard(&played(&slot, &mono(tone(hz, TONE_SECONDS)))[0], hz) / 0.5);
            if notched && dip {
                assert!(level < -60.0, "wanted WET 50% with a 1 ms copy to notch {hz} Hz past 60 dB, got {level:.1} dB");
            } else {
                assert!(level.abs() < 0.05, "wanted {hz} Hz at WET {wet} with a 1 ms copy within 0.05 dB of its input, got {level:+.2} dB");
            }
        }
    }
}

#[test]
fn the_flanger_plays_alike_at_any_level_and_never_answers_to_level() {
    let input = noise(1.0, SEED, 0.25);
    let loud: Vec<f32> = input.iter().map(|x| 16.0 * x).collect();
    for tweak in [|_: &mut FlangerStage| {}, |stage: &mut FlangerStage| stage.feedback = 1.0, |stage: &mut FlangerStage| (stage.feedback, stage.shape) = (-1.0, FlangerShape::Sine), |stage: &mut FlangerStage| (stage.feedback, stage.feedback_low_cut_hz, stage.feedback_high_cut_hz) = (1.0, 500.0, 20_000.0)] {
        let slot = flanger(tweak);
        assert!(!slot.reacts(true).input, "wanted the flanger never to answer to level, at {:?}", stage_of(&slot).bands[0].stage);
        let (quiet, hot) = (played(&slot, &mono(input.clone())), played(&slot, &mono(loud.clone())));
        let peak = hot[0].iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        let worst = quiet[0].iter().zip(&hot[0]).map(|(q, h)| (16.0 * q - h).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-5 * peak, "wanted an input 24 dB hotter to come out 24 dB hotter and otherwise alike, strayed {worst} against a peak of {peak} at {:?}", stage_of(&slot).bands[0].stage);
    }
}

#[test]
fn a_muted_band_silences_its_range_and_a_soloed_band_is_heard_alone() {
    let (low, high) = split_heard(&split(|_| {}));
    assert!(low.abs() < KEPT_DB && high.abs() < KEPT_DB, "wanted two plain bands to pass {LOW_HZ} and {HIGH_HZ} Hz within {KEPT_DB} dB, got {low:+.2} and {high:+.2} dB");
    for (label, tweak, low_gone) in [("band 1 muted", (|bands: &mut Bands<FlangerStage>| bands.bands[0].mute = true) as fn(&mut Bands<FlangerStage>), true), ("band 2 soloed", |bands| bands.bands[1].solo = true, true), ("band 2 muted", |bands| bands.bands[1].mute = true, false), ("band 1 soloed", |bands| bands.bands[0].solo = true, false)] {
        let (low, high) = split_heard(&split(tweak));
        let (gone, kept) = if low_gone { (low, high) } else { (high, low) };
        assert!(gone < GONE_DB && kept.abs() < KEPT_DB, "with {label} wanted one tone under {GONE_DB} dB and the other within {KEPT_DB} dB, got {LOW_HZ} Hz at {low:+.1} dB and {HIGH_HZ} Hz at {high:+.1} dB");
    }
}

#[test]
fn a_band_turned_off_passes_its_range_untouched_whatever_its_stage_holds() {
    let input = mono(noise(1.0, SEED, 0.5));
    let wild = FlangerStage { feedback: 1.0, depth: 1.0, center_ms: 9.0, rate_hz: 5.0, ..FlangerStage::DEFAULT };
    let off = |stage: FlangerStage| split(move |bands| (bands.bands[0].on, bands.bands[0].stage, bands.bands[0].output_db) = (false, stage, -12.0));
    let plain = played(&off(FlangerStage::DEFAULT), &input);
    assert_eq!(bits_alike(&played(&off(wild), &input), &plain), None, "wanted an off band to sound alike whatever its stage holds");
    let on = played(&split(move |bands| bands.bands[0].stage = wild), &input);
    assert!(bits_alike(&on, &plain).is_some(), "wanted the same band on to be heard flanging");
    let (low, high) = split_heard(&split(|bands| (bands.bands[0].on, bands.bands[0].output_db, bands.bands[0].input_db) = (false, -12.0, 12.0)));
    assert!(low.abs() < KEPT_DB && high.abs() < KEPT_DB, "wanted an off band's INPUT and OUTPUT left out, its {LOW_HZ} Hz within {KEPT_DB} dB, got {low:+.2} dB and {high:+.2} dB");
}

#[test]
fn a_bands_input_output_and_wet_act_on_its_range_alone() {
    for (label, tweak, wanted_low) in [("OUTPUT -12 dB", (|bands: &mut Bands<FlangerStage>| bands.bands[0].output_db = -12.0) as fn(&mut Bands<FlangerStage>), -12.0), ("INPUT +6 dB", |bands| bands.bands[0].input_db = 6.0, 6.0), ("INPUT -6 dB and OUTPUT +3 dB", |bands| (bands.bands[0].input_db, bands.bands[0].output_db) = (-6.0, 3.0), -3.0)] {
        let (low, high) = split_heard(&split(tweak));
        assert!((low - wanted_low).abs() < 0.2 && high.abs() < KEPT_DB, "with band 1 at {label} wanted {LOW_HZ} Hz at {wanted_low:+} dB and {HIGH_HZ} Hz unmoved, got {low:+.2} and {high:+.2} dB");
    }
    let notch = 125.0;
    let input = mono(tone(notch, TONE_SECONDS));
    let half = played(&split(|bands| (bands.bands[0].wet, bands.bands[0].stage.center_ms) = (0.5, 4.0)), &input);
    let full = played(&split(|bands| bands.bands[0].stage.center_ms = 4.0), &input);
    let (half, full) = (db(heard(&half[0], notch) / 0.5), db(heard(&full[0], notch) / 0.5));
    assert!(half < -40.0 && full.abs() < KEPT_DB, "wanted band 1 at WET 50% to notch {notch} Hz with its 4 ms copy and at 100% to keep it, got {half:+.1} and {full:+.2} dB");
    let input = mono(noise(1.0, SEED, 0.5));
    let dry = played(&split(|bands| bands.bands[0].wet = 0.0), &input);
    let off = played(&split(|bands| bands.bands[0].on = false), &input);
    assert_eq!(bits_alike(&dry, &off), None, "wanted band 1 at WET 0 to sound as band 1 off, bit for bit");
}

#[test]
fn moving_the_crossover_moves_which_band_a_tone_lands_in() {
    let middle = 2000.0;
    let input = mono(tone(middle, TONE_SECONDS));
    for (crossover, gone) in [(500.0, false), (8000.0, true)] {
        let slot = split(|bands| (bands.crossovers_hz, bands.bands[0].mute) = ([crossover, 12_000.0, 16_000.0], true));
        let level = db(heard(&played(&slot, &input)[0], middle) / 0.5);
        if gone {
            assert!(level < GONE_DB, "wanted {middle} Hz under a crossover at {crossover} Hz in muted band 1, under {GONE_DB} dB, got {level:+.1} dB");
        } else {
            assert!(level.abs() < KEPT_DB, "wanted {middle} Hz over a crossover at {crossover} Hz in band 2, kept within {KEPT_DB} dB, got {level:+.2} dB");
        }
    }
}

#[test]
fn an_old_motion_row_of_flanger_bands_opens_as_a_flanger_row_with_its_split() {
    let text = r#"{"kind":"motion","wet":0.6,"bandCount":2,"crossoversHz":[300,2500,9000],"crossoverSlope":"12","bands":[{"mode":"flanger","outputDb":-3,"flanger":{"centerMs":5,"feedback":-0.3,"mode":"tape","dry":0.4,"peakPolarity":true}},{"mode":"flanger","wet":0.5,"flanger":{"shape":"sine","feedbackHighCutHz":4000}}]}"#;
    let slot = opened(text);
    assert_eq!(slot.kind(), Kind::Flanger, "wanted the Motion row of flanger bands to open as a Flanger row");
    assert_eq!(slot.wet, 0.6, "wanted the row's wet kept");
    let bands = stage_of(&slot);
    assert_eq!((bands.band_count, bands.crossovers_hz, bands.slope), (2, [300.0, 2500.0, 9000.0], FreakSlope::TwoPole), "wanted the Motion row's two bands, crossovers and 12 slope kept");
    assert_eq!((bands.bands[0].on, bands.bands[0].output_db, bands.bands[0].stage), (true, -3.0, FlangerStage { center_ms: 5.0, feedback: -0.3, ..FlangerStage::DEFAULT }), "wanted band 1 on at its OUTPUT, CENTER and FEEDBACK, its old mode, dry and polarity dropped");
    assert_eq!((bands.bands[1].on, bands.bands[1].wet, bands.bands[1].stage), (true, 0.5, FlangerStage { shape: FlangerShape::Sine, feedback_high_cut_hz: 4000.0, ..FlangerStage::DEFAULT }), "wanted band 2 on at its WET, SHAPE and HIGH CUT");
    let saved = slot.to_json().write();
    assert!(!saved.contains("motion") && !saved.contains("mode") && !saved.contains("dry") && !saved.contains("peakPolarity"), "wanted the converted row saved as a Flanger row with no Motion, mode, dry or polarity key, got {saved}");
    assert_eq!(opened(&saved), slot, "wanted the converted row to reopen as itself from {saved}");
}

#[test]
fn a_motion_band_of_another_mode_comes_back_off_in_the_flanger_row() {
    let rack = rack_of(r#"{"kind":"motion","bandCount":3,"bands":[{"mode":"none"},{"mode":"flanger","flanger":{"depth":0.2}},{"mode":"chorus"}]}"#);
    let kinds: Vec<Kind> = rack.iter().map(Slot::kind).collect();
    assert_eq!(kinds, [Kind::Flanger, Kind::Chorus], "wanted a none, flanger and chorus Motion row to split into a Flanger row then a Chorus row");
    let flanger = stage_of(&rack[0]);
    let on: Vec<bool> = flanger.bands.iter().map(|band| band.on).collect();
    assert_eq!((flanger.band_count, on.as_slice()), (3, [false, true, false, true].as_slice()), "wanted the Flanger row on three bands with only band 2, its own, on below the count");
    assert_eq!(flanger.bands[1].stage.depth, 0.2, "wanted band 2's flanger kept");
}

#[test]
fn a_mixed_motion_row_in_a_song_splits_into_one_row_per_kind_in_order() {
    let text = r#"{"kind":"motion","bandCount":4,"crossoversHz":[200,1000,4000],"bands":[{"mode":"phaser"},{"mode":"flanger","flanger":{"centerMs":2}},{"mode":"chorus"},{"mode":"flanger","flanger":{"centerMs":8}}]}"#;
    let rack = rack_of(text);
    let kinds: Vec<Kind> = rack.iter().map(Slot::kind).collect();
    assert_eq!(kinds, [Kind::Phaser, Kind::Flanger, Kind::Chorus], "wanted the Motion row split by first appearance into Phaser, Flanger and Chorus rows");
    let flanger = stage_of(&rack[1]);
    let on: Vec<bool> = flanger.bands.iter().map(|band| band.on).collect();
    assert_eq!(on, [false, true, false, true], "wanted the Flanger row's bands 2 and 4 on and the phaser and chorus bands off");
    assert_eq!((flanger.band_count, flanger.crossovers_hz, flanger.bands[1].stage.center_ms, flanger.bands[3].stage.center_ms), (4, [200.0, 1000.0, 4000.0], 2.0, 8.0), "wanted the Flanger row to keep four bands, the crossovers and each band's CENTER");
    assert_eq!(opened(text).kind(), Kind::Phaser, "wanted the row read alone to open as its first kind, the Phaser");
}
