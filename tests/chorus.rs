use bp::division::Division;
use bp::face::{Faced, View};
use bp::fx::params::bands::{Band, Bands};
use bp::fx::params::chorus::{HighCut, LowCut, PARAMS};
use bp::fx::params::{ChorusMode, ChorusShape, ChorusStage, Filter};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::Row;
use bp::schema::Fields;
use std::f64::consts::{FRAC_PI_2, TAU};
use support::{BLOCK, SAMPLE_RATE, amplitude, banded, centre, first_frame_apart, one_band, one_stage};

const BPM: f64 = 120.0;
const SLOW_BPM: f64 = 90.0;
const PER_MS: f64 = SAMPLE_RATE / 1000.0;
const BAND: &str = "CHORUS 1";
const FIRST_FILTER: &str = "CHORUS 1 FILTER 1";
const SECOND_FILTER: &str = "CHORUS 1 FILTER 2";
const NEAREST_SAMPLES: f64 = 1.5;
const SWING_MS: f64 = 5.0;
const ENSEMBLE_SWING_MS: f64 = 6.0;
const CLASSIC_SWING: f64 = 0.7;
const FEEDBACK_MOST: f64 = 0.3;
const ENSEMBLE_FEEDBACK_MOST: f64 = 0.15;
const STILL_SAMPLES: f64 = 0.5;
const SWEPT_SAMPLES: f64 = 1.0;
const WEIGHED: f64 = 2e-3;
const SILENT_WEIGHT: f64 = 1e-6;
const EVERY_MS: f64 = 20.0;
const SWEEP_SECONDS: f64 = 2.0;
const TONE_SECONDS: f64 = 0.5;
const SETTLED_SECONDS: f64 = 0.1;
const TONE: f32 = 0.5;
const BAND_TONE: f32 = 0.25;
const LOW_HZ: f64 = 200.0;
const HIGH_HZ: f64 = 5000.0;
const SPLIT_HZ: f64 = 1000.0;
const KEPT_DB: f64 = 0.2;
const GONE_DB: f64 = -40.0;
const LEVEL_DB: f64 = 0.1;
const NOISE_SECONDS: f64 = 0.12;
const VIEW: View = View { page: 0, tray: None };

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug)]
struct Heard {
    weight: f64,
    ms: f64,
}

fn clock(done: usize, bpm: f64) -> Clock {
    Clock { sample_rate: SAMPLE_RATE, bpm, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / bpm }) }
}

fn played_at(slot: &Slot, input: &Stereo, bpm: f64) -> Stereo {
    let mut effect = Effect::new(slot.kind(), SAMPLE_RATE, BLOCK);
    let [mut left, mut right] = input.clone();
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock(done, bpm));
        done += n;
    }
    [left, right]
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    played_at(slot, input, BPM)
}

fn chorus(stage: ChorusStage) -> Slot {
    one_stage(stage)
}

fn still() -> ChorusStage {
    ChorusStage { depth: 0.0, ..ChorusStage::DEFAULT }
}

fn wet_only(stage: ChorusStage) -> Slot {
    chorus(ChorusStage { crossfade: true, ..stage })
}

fn frames_of(ms: f64) -> usize {
    (ms * PER_MS).round() as usize
}

fn clicks(seconds: f64, every_ms: f64) -> Stereo {
    let mut samples = vec![0.0; frames_of(seconds * 1000.0)];
    let mut at = 0.0;
    while frames_of(at) < samples.len() {
        samples[frames_of(at)] = 1.0;
        at += every_ms;
    }
    [samples.clone(), samples]
}

fn click(ms: f64) -> Stereo {
    clicks(ms / 1000.0, ms * 2.0)
}

fn tones(parts: &[(f64, f32)], seconds: f64) -> Stereo {
    let samples: Vec<f32> = (0..frames_of(seconds * 1000.0)).map(|i| parts.iter().map(|&(hz, level)| level * (TAU * hz * i as f64 / SAMPLE_RATE).sin() as f32).sum()).collect();
    [samples.clone(), samples]
}

fn noise(seconds: f64) -> Stereo {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32 * 0.5
    };
    let n = frames_of(seconds * 1000.0);
    let left: Vec<f32> = (0..n).map(|_| next()).collect();
    let right: Vec<f32> = (0..n).map(|_| next()).collect();
    [left, right]
}

fn heard(samples: &[f32], from: usize, from_ms: f64, to_ms: f64) -> Heard {
    let (start, end) = (from + frames_of(from_ms), (from + frames_of(to_ms)).min(samples.len()));
    let weight: f64 = samples[start..end].iter().map(|&x| f64::from(x)).sum();
    let moment: f64 = samples[start..end].iter().enumerate().map(|(i, &x)| (start + i - from) as f64 * f64::from(x)).sum();
    Heard { weight, ms: moment / weight / PER_MS }
}

fn copy_near(samples: &[f32], ms: f64) -> Heard {
    heard(samples, 0, ms - 0.5, ms + 0.5)
}

fn level(samples: &[f32], hz: f64) -> f64 {
    amplitude(&samples[frames_of(SETTLED_SECONDS * 1000.0)..], hz)
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

fn bin(samples: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &x) in samples.iter().enumerate() {
        let angle = TAU * hz * i as f64 / SAMPLE_RATE;
        re += f64::from(x) * angle.cos();
        im -= f64::from(x) * angle.sin();
    }
    re.hypot(im)
}

fn sine(phase: f64) -> f64 {
    (TAU * phase).sin()
}

fn triangle(phase: f64) -> f64 {
    4.0 * (phase - phase.floor() - 0.5).abs() - 1.0
}

fn wave(shape: ChorusShape, phase: f64) -> f64 {
    match shape {
        ChorusShape::Triangle => triangle(phase),
        ChorusShape::Sine => sine(phase),
    }
}

fn reach_ms(depth: f64, unit_ms: f64, nearest_ms: f64) -> f64 {
    (depth * unit_ms).min(nearest_ms - NEAREST_SAMPLES / PER_MS)
}

fn swept(slot: &Slot, bpm: f64, from_ms: f64, to_ms: f64) -> Vec<(f64, f64)> {
    let out = played_at(slot, &clicks(SWEEP_SECONDS, EVERY_MS), bpm);
    let mut found = Vec::new();
    let mut at = 0.0;
    while frames_of(at + to_ms) <= out[0].len() {
        let copy = heard(&out[0], frames_of(at), from_ms, to_ms);
        found.push(((at + copy.ms) / 1000.0, copy.ms));
        at += EVERY_MS;
    }
    found
}

fn worst_miss(found: &[(f64, f64)], wanted: impl Fn(f64) -> f64) -> (f64, f64, f64) {
    found.iter().map(|&(seconds, ms)| ((ms - wanted(seconds)).abs() * PER_MS, seconds, ms)).fold((0.0, 0.0, 0.0), |worst, miss| if miss.0 > worst.0 || miss.0.is_nan() { miss } else { worst })
}

fn stage_of(slot: &Slot) -> ChorusStage {
    match slot.params {
        Params::Chorus(bands) => bands.bands[0].stage,
        other => panic!("wanted a Chorus row, got {other:?}"),
    }
}

fn opened(text: &str) -> Slot {
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {text} to parse"));
    match Row::from_json(&json) {
        Some(Row::Effect(slot)) if slot.kind() == Kind::Chorus => slot,
        other => panic!("wanted {text} to open as a Chorus row, got {other:?}"),
    }
}

fn manual() -> Json {
    let mut fields = Fields::new();
    Slot::manual(Kind::Chorus, &mut fields);
    fields.into_json()
}

fn stage_manual() -> Json {
    let manual = manual();
    let bands = manual.get("bands").and_then(Json::as_array).unwrap_or_else(|| panic!("wanted the Chorus manual to list its bands, got {}", manual.write()));
    bands.get(1).and_then(|band| band.get("chorus")).cloned().unwrap_or_else(|| panic!("wanted each band's chorus keys in the manual, got {}", manual.write()))
}

fn keys(json: &Json) -> Vec<String> {
    match json {
        Json::Object(fields) => fields.iter().map(|(key, _)| key.clone()).collect(),
        other => panic!("wanted an object, got {}", other.write()),
    }
}

fn line<'a>(json: &'a Json, key: &str) -> &'a str {
    json.get(key).and_then(Json::as_str).unwrap_or_else(|| panic!("wanted {key} described in the manual, got {}", json.write()))
}

fn says(text: &str, wanted: &str) -> bool {
    text == wanted || text.starts_with(&format!("{wanted}: "))
}

fn offered(slot: &Slot, name: &str) -> bool {
    let rect = slot.automated_rect(BAND, name, VIEW).unwrap_or_else(|| panic!("wanted {BAND} {name} on the chorus's face"));
    let (x, y) = centre(rect);
    slot.armable_at(x, y, VIEW) == Some((BAND, name))
}

fn two_bands(low: Band<ChorusStage>, high: Band<ChorusStage>, split_hz: f64) -> Slot {
    let mut bands = Bands::<ChorusStage> { band_count: 2, crossovers_hz: [split_hz, 12_000.0, 16_000.0], ..Bands::DEFAULT };
    bands.bands[0] = low;
    bands.bands[1] = high;
    banded(bands)
}

fn silencing() -> Band<ChorusStage> {
    Band { stage: ChorusStage { crossfade: true, level: 0.0, ..still() }, ..Band::DEFAULT }
}

fn off() -> Band<ChorusStage> {
    Band { on: false, ..Band::DEFAULT }
}

fn band_levels(slot: &Slot, input: &Stereo, tones: &[f64]) -> Vec<f64> {
    let out = played(slot, input);
    tones.iter().map(|&hz| db(level(&out[0], hz) / level(&input[0], hz))).collect()
}

#[test]
fn a_new_chorus_row_is_one_band_on_at_full_wet_with_every_default() {
    let slot = Slot::new(Kind::Chorus);
    assert_eq!((slot.wet, slot.bypass, slot.times), (1.0, false, 1), "wanted a new Chorus row at full wet, not bypassed, played once");
    let Params::Chorus(bands) = slot.params else { panic!("wanted a new Chorus row to hold chorus bands, got {:?}", slot.params) };
    assert_eq!(bands.band_count, 1, "wanted a new Chorus row of one band");
    let band = bands.bands[0];
    assert_eq!((band.on, band.solo, band.mute, band.input_db, band.output_db, band.wet), (true, false, false, 0.0, 0.0, 1.0), "wanted the band on, unsoloed, unmuted, at unity in and out and full wet");
    let wanted = ChorusStage {
        mode: ChorusMode::Standard,
        shape: ChorusShape::Triangle,
        sync: false,
        division: Division::Quarter,
        rate_hz: 0.5,
        depth: 0.5,
        center_ms: 11.0,
        far_center_ms: 0.0,
        far_phase: 0.5,
        pair_level: 0.74,
        dual_ratio: 1.5,
        dual_lag: 0.13,
        spread: 1.0,
        start_phase: 0.0,
        fast_mix: 0.3,
        fast_ratio: 10.0,
        fast_floor_hz: 6.0,
        spacing_ms: 3.0,
        feedback: 0.0,
        filter1: LowCut { on: false, hz: 80.0, q: Filter::FLAT_Q },
        filter2: HighCut { hz: 16_000.0 },
        width: 1.0,
        level: 0.85,
        trim_db: 0.0,
        crossfade: false,
        dual: false,
    };
    assert_eq!(band.stage, wanted, "wanted the band's chorus at every documented default");
    assert_eq!(slot.to_json().write(), Json::Object(vec![(String::from("kind"), Json::from("chorus"))]).write(), "wanted a new Chorus row saved as its kind alone");
    assert_eq!(slot.views(), 1, "wanted one view for a chorus band");
}

#[test]
fn the_manual_lists_every_kept_chorus_key_with_its_range_and_default() {
    let manual = stage_manual();
    let order = ["mode", "shape", "sync", "division", "rateHz", "depth", "centerMs", "farCenterMs", "farPhase", "pairLevel", "dualRatio", "dualLag", "spread", "startPhase", "fastMix", "fastRatio", "fastFloorHz", "spacingMs", "feedback", "filter1", "filter2", "width", "level", "trimDb", "crossfade", "dual"];
    assert_eq!(keys(&manual), order, "wanted the chorus's manual to list exactly its kept keys");
    let lines = [
        ("mode", "one of standard, ensemble, classic; default standard"),
        ("shape", "one of triangle, sine; default triangle"),
        ("sync", "true or false, default false"),
        ("rateHz", "number 0.05 to 32, default 0.5"),
        ("depth", "number 0 to 5, default 0.5"),
        ("centerMs", "number 1 to 40, default 11"),
        ("farCenterMs", "number 0 to 75, default 0"),
        ("farPhase", "number 0 to 1, default 0.5"),
        ("pairLevel", "number 0 to 0.74, default 0.74"),
        ("dualRatio", "number 1 to 3, default 1.5"),
        ("dualLag", "number 0 to 1, default 0.13"),
        ("spread", "number 0 to 1, default 1"),
        ("startPhase", "number 0 to 1, default 0"),
        ("fastMix", "number 0 to 1, default 0.3"),
        ("fastRatio", "number 1 to 20, default 10"),
        ("fastFloorHz", "number 0 to 20, default 6"),
        ("spacingMs", "number 0 to 5, default 3"),
        ("feedback", "number 0 to 1, default 0"),
        ("width", "number 0 to 1.5, default 1"),
        ("level", "number 0 to 1.2, default 0.85"),
        ("trimDb", "number -24 to 24, default 0"),
        ("crossfade", "true or false, default false"),
        ("dual", "true or false, default false"),
    ];
    let wrong: Vec<String> = lines.iter().filter(|(key, wanted)| !says(line(&manual, key), wanted)).map(|(key, wanted)| format!("{key}: wanted {wanted:?}, got {:?}", line(&manual, key))).collect();
    assert!(wrong.is_empty(), "wanted each chorus key's range and default in the manual, got {wrong:#?}");
    let division = line(&manual, "division");
    let missing: Vec<&str> = Division::ALL.iter().map(|division| division.name()).filter(|name| !division.contains(name)).collect();
    assert!(missing.is_empty() && division.contains(&format!("default {}", Division::Quarter.name())), "wanted division to offer every tempo division, default a quarter, got {division:?} missing {missing:?}");
    let first = manual.get("filter1").expect("wanted filter1 in the manual");
    let second = manual.get("filter2").expect("wanted filter2 in the manual");
    assert_eq!((keys(first), keys(second)), (vec![String::from("on"), String::from("cutoffHz"), String::from("q")], vec![String::from("cutoffHz")]), "wanted filter1 to keep on, cutoffHz and q and filter2 its cutoffHz alone");
    let filters = [
        (first, "on", String::from("true or false, default false")),
        (first, "cutoffHz", String::from("number 20 to 20000, default 80")),
        (first, "q", format!("number 0.25 to 10, default {}", json::number(Filter::FLAT_Q))),
        (second, "cutoffHz", String::from("number 20 to 20000, default 16000")),
    ];
    let wrong: Vec<String> = filters.iter().filter(|(json, key, wanted)| !says(line(json, key), wanted)).map(|(json, key, wanted)| format!("{key}: wanted {wanted:?}, got {:?}", line(json, key))).collect();
    assert!(wrong.is_empty(), "wanted the two filters' ranges and defaults in the manual, got {wrong:#?}");
}

#[test]
fn the_manual_tells_the_chorus_filters_apart() {
    let manual = stage_manual();
    let first = manual.get("filter1").expect("wanted filter1 in the manual");
    let second = manual.get("filter2").expect("wanted filter2 in the manual");
    let told = [("filter1.on", line(first, "on"), "filter on"), ("filter1.cutoffHz", line(first, "cutoffHz"), "high-pass"), ("filter1.q", line(first, "q"), "resonance"), ("filter2.cutoffHz", line(second, "cutoffHz"), "low-pass")];
    let untold: Vec<String> = told.iter().filter(|(_, text, word)| !text.contains(word)).map(|(key, text, word)| format!("{key}: wanted {word:?} told, got {text:?}")).collect();
    assert!(untold.is_empty(), "wanted the manual to tell filter1 as the wet's resonant high-pass and filter2 as its low-pass, as the face does, got {untold:#?}");
}

#[test]
fn the_removed_chorus_controls_are_gone_from_its_modes_its_knobs_and_its_face() {
    assert_eq!(ChorusMode::KEYS, ["standard", "ensemble", "classic"], "wanted Standard, Ensemble and Classic the only chorus modes");
    assert_eq!(ChorusShape::KEYS, ["triangle", "sine"], "wanted Triangle and Sine the only chorus shapes");
    let mut slot = Slot::new(Kind::Chorus);
    assert_eq!(slot.params.steps(BAND, "MODE"), ["Standard", "Ensemble", "Classic"], "wanted MODE to offer three modes on the face");
    assert_eq!(slot.params.steps(BAND, "SHAPE"), ["Triangle", "Sine"], "wanted SHAPE to offer Triangle and Sine on the face");
    slot.assign(BAND, "MODE", 9.0);
    assert_eq!(stage_of(&slot).mode, ChorusMode::Classic, "wanted the last MODE the face can reach to be Classic");
    let gone = [(FIRST_FILTER, "TYPE"), (FIRST_FILTER, "SLOPE"), (FIRST_FILTER, "RESONANT"), (SECOND_FILTER, "ON"), (SECOND_FILTER, "TYPE"), (SECOND_FILTER, "SLOPE"), (SECOND_FILTER, "RESONANT"), (SECOND_FILTER, "Q")];
    let knobs = Kind::Chorus.knobs();
    let still_there: Vec<String> = gone
        .iter()
        .filter(|(band, name)| slot.assign(band, name, 1.0).is_some() || slot.automatable_of(band, name).is_some() || knobs.iter().any(|knob| (knob.band, knob.name) == (*band, *name)) || PARAMS.iter().any(|param| (param.band, param.name) == (*band, *name)))
        .map(|(band, name)| format!("{band} {name}"))
        .collect();
    assert!(still_there.is_empty(), "wanted the filters' removed controls gone from the face, the knobs and the params, found {still_there:?}");
    let kept = [(FIRST_FILTER, "ON"), (FIRST_FILTER, "FREQ"), (FIRST_FILTER, "Q"), (SECOND_FILTER, "FREQ")];
    let missing: Vec<String> = kept.iter().filter(|(band, name)| slot.assign(band, name, 1.0).is_none()).map(|(band, name)| format!("{band} {name}")).collect();
    assert!(missing.is_empty(), "wanted FILTER 1 ON, FREQ and Q and FILTER 2 FREQ still on the face, missing {missing:?}");
}

#[test]
fn a_chorus_saved_with_removed_keys_opens_on_the_kept_ones_and_saves_without_them() {
    for mode in ["vintage", "spatial"] {
        let text = format!(
            r#"{{"kind":"chorus","bands":[{{"chorus":{{"mode":"{mode}","filter1":{{"on":true,"type":"lowpass","slopeDb":24,"resonant":false,"cutoffHz":500,"q":2}},"filter2":{{"on":false,"type":"highpass","slopeDb":24,"resonant":true,"q":4,"cutoffHz":2000}}}}}}]}}"#
        );
        let slot = opened(&text);
        let stage = stage_of(&slot);
        assert_eq!(stage.mode, ChorusMode::Standard, "wanted a {mode} chorus to open as Standard");
        assert_eq!((stage.filter1, stage.filter2), (LowCut { on: true, hz: 500.0, q: 2.0 }, HighCut { hz: 2000.0 }), "wanted the {mode} chorus's filters to keep their on, cutoffs and the high-pass's q, and nothing else");
        let saved = slot.to_json().write();
        let stale: Vec<&str> = ["vintage", "spatial", "type", "slopeDb", "resonant", "lowpass", "highpass"].into_iter().filter(|word| saved.contains(word)).collect();
        assert!(stale.is_empty(), "wanted the {mode} chorus saved without its removed keys, found {stale:?} in {saved}");
        let second = json::parse(&saved).and_then(|json| json.get("bands")?.as_array()?.first()?.get("chorus")?.get("filter2").cloned()).unwrap_or_else(|| panic!("wanted filter2 saved, got {saved}"));
        assert_eq!(keys(&second), ["cutoffHz"], "wanted filter2 saved with its cutoff alone, got {}", second.write());
    }
}

#[test]
fn each_surfaced_chorus_knob_sits_on_the_face_and_clamps_to_its_range() {
    let table: [(&str, &str, fn(&ChorusStage) -> f64, f64, f64, f64); 8] = [
        ("LEVEL", "level", |s| s.level, 0.0, 1.2, 0.85),
        ("PAIR LEVEL", "pairLevel", |s| s.pair_level, 0.0, 0.74, 0.74),
        ("DUAL RATIO", "dualRatio", |s| s.dual_ratio, 1.0, 3.0, 1.5),
        ("DUAL LAG", "dualLag", |s| s.dual_lag, 0.0, 1.0, 0.13),
        ("FAST", "fastMix", |s| s.fast_mix, 0.0, 1.0, 0.3),
        ("FAST RATIO", "fastRatio", |s| s.fast_ratio, 1.0, 20.0, 10.0),
        ("FAST FLOOR", "fastFloorHz", |s| s.fast_floor_hz, 0.0, 20.0, 6.0),
        ("SPACING", "spacingMs", |s| s.spacing_ms, 0.0, 5.0, 3.0),
    ];
    let mut wrong = Vec::new();
    for (name, key, get, low, high, default) in table {
        let mut slot = Slot::new(Kind::Chorus);
        let Some((cell, _, _)) = slot.automatable_of(BAND, name) else {
            wrong.push(format!("{name}: not a knob on the face"));
            continue;
        };
        let shown = slot.setting_of(cell).map(|(_, _, value)| value);
        let (above, below) = (high + 100.0, low - 100.0);
        slot.assign(BAND, name, above);
        let top = get(&stage_of(&slot));
        slot.assign(BAND, name, below);
        let bottom = get(&stage_of(&slot));
        let read = |value: f64| get(&stage_of(&opened(&format!(r#"{{"kind":"chorus","bands":[{{"chorus":{{"{key}":{value}}}}}]}}"#))));
        let (saved_top, saved_bottom) = (read(above), read(below));
        if shown != Some(default) || top != high || bottom != low || saved_top != high || saved_bottom != low {
            wrong.push(format!("{name}: shown {shown:?} (wanted {default}), face {bottom}..{top}, saved {saved_bottom}..{saved_top} (wanted {low}..{high})"));
        }
    }
    let mut slot = Slot::new(Kind::Chorus);
    slot.assign(BAND, "SHAPE", 1.0);
    let sine = stage_of(&slot).shape;
    slot.assign(BAND, "SHAPE", 0.0);
    let triangle = stage_of(&slot).shape;
    if (sine, triangle) != (ChorusShape::Sine, ChorusShape::Triangle) {
        wrong.push(format!("SHAPE: picked {sine:?} and {triangle:?}"));
    }
    assert!(wrong.is_empty(), "wanted every surfaced chorus knob on band 1's face at its default and held to its range on the face and through the save, got {wrong:#?}");
}

#[test]
fn level_sets_the_copies_share_in_every_mode_and_defaults_to_the_old_85_percent() {
    let setups: [(&str, ChorusStage); 4] = [
        ("Standard", still()),
        ("Classic", ChorusStage { mode: ChorusMode::Classic, ..still() }),
        ("Ensemble", ChorusStage { mode: ChorusMode::Ensemble, spacing_ms: 0.0, ..still() }),
        ("Standard under CROSSFADE", ChorusStage { crossfade: true, ..still() }),
    ];
    let mut wrong = Vec::new();
    for (label, stage) in setups {
        for level in [ChorusStage::DEFAULT.level, 0.0, 0.5, ChorusStage::MAX_LEVEL] {
            let out = played(&chorus(ChorusStage { level, ..stage }), &click(30.0));
            let copy = copy_near(&out[0], 11.0);
            if (copy.weight - level).abs() > WEIGHED {
                wrong.push(format!("{label} at LEVEL {level}: the copy at 11 ms weighed {:.4}", copy.weight));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted the one copy of a click to weigh LEVEL, 0.85 by default, in every mode and under CROSSFADE, got {wrong:#?}");
}

#[test]
fn second_tap_level_sets_each_of_two_taps_and_defaults_to_the_old_74_percent() {
    let setups: [(&str, ChorusStage, [f64; 2]); 3] = [
        ("DUAL", ChorusStage { dual: true, ..still() }, [11.0, 16.5]),
        ("a far tap at 30 ms", ChorusStage { far_center_ms: 30.0, ..still() }, [11.0, 30.0]),
        ("Ensemble DUAL", ChorusStage { mode: ChorusMode::Ensemble, dual: true, spacing_ms: 0.0, ..still() }, [11.0, 16.5]),
    ];
    let mut wrong = Vec::new();
    for (label, stage, taps) in setups {
        for pair_level in [ChorusStage::DEFAULT.pair_level, 0.37, 0.0] {
            let out = played(&chorus(ChorusStage { pair_level, ..stage }), &click(40.0));
            let wanted = stage.level * pair_level;
            for ms in taps {
                let copy = copy_near(&out[0], ms);
                if (copy.weight - wanted).abs() > WEIGHED || (pair_level > 0.0 && (copy.ms - ms).abs() * PER_MS > STILL_SAMPLES) {
                    wrong.push(format!("{label} at SECOND TAP LEVEL {pair_level}: the tap at {ms} ms weighed {:.4} at {:.4} ms, wanted {wanted:.4}", copy.weight, copy.ms));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "wanted each of two taps to weigh LEVEL times SECOND TAP LEVEL, 0.85 x 0.74 by default, got {wrong:#?}");
}

#[test]
fn dual_ratio_places_the_second_tap_at_its_multiple_of_center() {
    let mut wrong = Vec::new();
    let each = ChorusStage::DEFAULT.level * ChorusStage::DEFAULT.pair_level;
    for ratio in [1.5, 2.0, 3.0] {
        let out = played(&chorus(ChorusStage { dual: true, dual_ratio: ratio, center_ms: 10.0, ..still() }), &click(40.0));
        for ms in [10.0, 10.0 * ratio] {
            let copy = copy_near(&out[0], ms);
            if (copy.weight - each).abs() > WEIGHED || (copy.ms - ms).abs() * PER_MS > STILL_SAMPLES {
                wrong.push(format!("DUAL RATIO {ratio}: wanted a tap at {ms} ms weighing {each:.4}, got {:.4} at {:.4} ms", copy.weight, copy.ms));
            }
        }
    }
    let out = played(&chorus(ChorusStage { dual: true, dual_ratio: 1.0, center_ms: 10.0, ..still() }), &click(40.0));
    let both = copy_near(&out[0], 10.0);
    if (both.weight - 2.0 * each).abs() > WEIGHED {
        wrong.push(format!("DUAL RATIO 1: wanted both taps on one another at 10 ms weighing {:.4}, got {:.4} at {:.4} ms", 2.0 * each, both.weight, both.ms));
    }
    assert!(wrong.is_empty(), "wanted DUAL's second tap at DUAL RATIO times CENTER, got {wrong:#?}");
}

#[test]
fn dual_lag_sets_how_far_the_second_tap_trails_the_other_sides_sweep() {
    let reach = reach_ms(0.4, SWING_MS, 10.0);
    let mut wrong = Vec::new();
    for (spread, start, lag) in [(0.0, 0.0, 0.0), (0.0, 0.0, 0.25), (0.0, 0.0, 0.5), (0.0, 0.0, 0.75), (0.0, 0.0, ChorusStage::DEFAULT.dual_lag), (1.0, 0.25, 0.0), (1.0, 0.25, 0.25)] {
        let stage = ChorusStage { dual: true, shape: ChorusShape::Sine, rate_hz: 0.05, depth: 0.4, center_ms: 10.0, spread, start_phase: start, dual_lag: lag, ..ChorusStage::DEFAULT };
        let out = played(&chorus(stage), &click(40.0));
        for (side, own, other) in [("left", start, start + 0.5 * spread), ("right", start + 0.5 * spread, start)] {
            let samples = &out[usize::from(side == "right")];
            let near = heard(samples, 0, 7.0, 12.6);
            let far = heard(samples, 0, 12.6, 17.5);
            let near_wanted = 10.0 + reach * sine(own + 0.05 * near.ms / 1000.0);
            let far_wanted = 15.0 + reach * sine(other + lag + 0.05 * far.ms / 1000.0);
            if (near.ms - near_wanted).abs() * PER_MS > STILL_SAMPLES || (far.ms - far_wanted).abs() * PER_MS > STILL_SAMPLES {
                wrong.push(format!("SPREAD {spread}, PHASE {start}, DUAL LAG {lag}, {side}: wanted taps at {near_wanted:.3} and {far_wanted:.3} ms, got {:.3} and {:.3}", near.ms, far.ms));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted DUAL's second tap swept by the other side's LFO, DUAL LAG behind it, got {wrong:#?}");
}

#[test]
fn shape_and_phase_set_the_sweeps_wave_and_where_it_starts() {
    let reach = reach_ms(0.4, SWING_MS, 10.0);
    let mut wrong = Vec::new();
    for shape in [ChorusShape::Triangle, ChorusShape::Sine] {
        for start in [0.0, 0.125, 0.25, 0.375, 0.5, 0.75] {
            let stage = ChorusStage { shape, rate_hz: 0.05, depth: 0.4, center_ms: 10.0, start_phase: start, ..ChorusStage::DEFAULT };
            let copy = heard(&played(&chorus(stage), &click(20.0))[0], 0, 7.0, 13.0);
            let wanted = 10.0 + reach * wave(shape, start + 0.05 * copy.ms / 1000.0);
            if (copy.ms - wanted).abs() * PER_MS > STILL_SAMPLES {
                wrong.push(format!("{shape:?} from PHASE {start}: wanted the first copy at {wanted:.3} ms, got {:.3}", copy.ms));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted the first copy read where SHAPE's wave stands at PHASE, Triangle from its top and Sine from its middle, got {wrong:#?}");
}

#[test]
fn classic_sweeps_on_a_log_curve_around_center() {
    let mut wrong = Vec::new();
    for (shape, start, swing) in [(ChorusShape::Sine, 0.0, 0.0), (ChorusShape::Sine, 0.25, 1.0), (ChorusShape::Sine, 0.75, -1.0), (ChorusShape::Triangle, 0.0, 1.0), (ChorusShape::Triangle, 0.5, -1.0)] {
        let stage = ChorusStage { mode: ChorusMode::Classic, shape, rate_hz: 0.05, depth: 1.0, center_ms: 10.0, start_phase: start, crossfade: true, ..ChorusStage::DEFAULT };
        let copy = heard(&played(&chorus(stage), &click(30.0))[0], 0, 1.0, 25.0);
        let wanted = 10.0 * (CLASSIC_SWING * wave(shape, start + 0.05 * copy.ms / 1000.0)).exp();
        assert!((wave(shape, start) - swing).abs() < 1e-9, "wanted {shape:?} at PHASE {start} to stand at {swing}");
        if (copy.ms - wanted).abs() * PER_MS > SWEPT_SAMPLES {
            wrong.push(format!("{shape:?} from PHASE {start}: wanted the copy at {wanted:.3} ms, got {:.3}", copy.ms));
        }
    }
    assert!(wrong.is_empty(), "wanted Classic at DEPTH 100% to read CENTER times e to the 0.7 times the wave, 20.14 ms at the top and 4.97 at the bottom of a 10 ms centre, got {wrong:#?}");
}

#[test]
fn depth_swings_five_ms_a_unit_and_never_reads_nearer_than_a_sample_and_a_half() {
    let mut wrong = Vec::new();
    for (depth, start) in [(0.0, 0.25), (0.5, 0.25), (1.0, 0.25), (1.0, 0.75), (2.0, 0.25), (ChorusStage::MAX_DEPTH, 0.25), (ChorusStage::MAX_DEPTH, 0.75)] {
        let stage = ChorusStage { shape: ChorusShape::Sine, rate_hz: 0.05, depth, center_ms: 10.0, start_phase: start, crossfade: true, ..ChorusStage::DEFAULT };
        let copy = heard(&played(&chorus(stage), &click(30.0))[0], 0, 0.0, 25.0);
        let wanted = 10.0 + reach_ms(depth, SWING_MS, 10.0) * sine(start + 0.05 * copy.ms / 1000.0);
        if (copy.ms - wanted).abs() * PER_MS > STILL_SAMPLES || copy.ms * PER_MS < NEAREST_SAMPLES {
            wrong.push(format!("DEPTH {depth} from PHASE {start}: wanted the copy at {wanted:.4} ms, got {:.4}", copy.ms));
        }
    }
    assert!(wrong.is_empty(), "wanted DEPTH to swing 5 ms each way per 100% around a 10 ms CENTER, held a sample and a half from the input, got {wrong:#?}");
}

#[test]
fn center_sets_the_middle_delay_from_one_to_forty_ms() {
    let mut wrong = Vec::new();
    for center in [1.0, 11.0, 25.0, 40.0] {
        let out = played(&wet_only(ChorusStage { center_ms: center, ..still() }), &click(50.0));
        let copy = copy_near(&out[0], center);
        if (copy.ms - center).abs() * PER_MS > STILL_SAMPLES || (copy.weight - ChorusStage::DEFAULT.level).abs() > WEIGHED {
            wrong.push(format!("CENTER {center}: got the copy at {:.4} ms weighing {:.4}", copy.ms, copy.weight));
        }
    }
    assert!(wrong.is_empty(), "wanted the copy of a click at CENTER with no DEPTH, got {wrong:#?}");
}

#[test]
fn rate_runs_the_sweep_at_its_hertz_whatever_the_tempo() {
    let reach = reach_ms(0.4, SWING_MS, 10.0);
    let mut wrong = Vec::new();
    for (shape, rate) in [(ChorusShape::Sine, 1.0), (ChorusShape::Sine, 3.0), (ChorusShape::Triangle, 2.0)] {
        let slot = chorus(ChorusStage { shape, rate_hz: rate, depth: 0.4, center_ms: 10.0, ..ChorusStage::DEFAULT });
        let found = swept(&slot, BPM, 6.5, 13.5);
        let (miss, at, ms) = worst_miss(&found, |seconds| 10.0 + reach * wave(shape, rate * seconds));
        if miss > SWEPT_SAMPLES {
            wrong.push(format!("{shape:?} at RATE {rate} Hz: the copy at {at:.3} s read {ms:.3} ms, {miss:.2} samples off the sweep"));
        }
        let input = clicks(0.5, EVERY_MS);
        if first_frame_apart(&played_at(&slot, &input, BPM)[0], &played_at(&slot, &input, SLOW_BPM)[0]).is_some() {
            wrong.push(format!("{shape:?} at RATE {rate} Hz: played differently at {BPM} and {SLOW_BPM} BPM"));
        }
    }
    assert!(wrong.is_empty(), "wanted every copy over {SWEEP_SECONDS} s read on the wave at RATE, the tempo aside, got {wrong:#?}");
}

#[test]
fn sync_locks_the_sweep_to_the_tempo_and_ignores_rate() {
    let reach = reach_ms(0.4, SWING_MS, 10.0);
    let mut wrong = Vec::new();
    for (division, bpm) in [(Division::Quarter, BPM), (Division::Quarter, SLOW_BPM), (Division::Half, BPM)] {
        let hz = bpm / 60.0 / division.beats();
        let slot = chorus(ChorusStage { sync: true, division, rate_hz: 0.05, shape: ChorusShape::Sine, depth: 0.4, center_ms: 10.0, ..ChorusStage::DEFAULT });
        let found = swept(&slot, bpm, 6.5, 13.5);
        let (miss, at, ms) = worst_miss(&found, |seconds| 10.0 + reach * sine(hz * seconds));
        if miss > SWEPT_SAMPLES {
            wrong.push(format!("{} at {bpm} BPM, wanted {hz} Hz: the copy at {at:.3} s read {ms:.3} ms, {miss:.2} samples off", division.name()));
        }
    }
    assert!(wrong.is_empty(), "wanted a synced sweep at the division's rate in the song's tempo, its RATE of 0.05 Hz ignored, got {wrong:#?}");
}

#[test]
fn spread_offsets_the_right_sweep_by_up_to_half_a_turn() {
    let reach = reach_ms(0.4, SWING_MS, 10.0);
    let mut wrong = Vec::new();
    for spread in [0.0, 0.5, 1.0] {
        let stage = ChorusStage { shape: ChorusShape::Sine, rate_hz: 0.05, depth: 0.4, center_ms: 10.0, start_phase: 0.25, spread, ..ChorusStage::DEFAULT };
        let out = played(&chorus(stage), &click(20.0));
        for (side, phase) in [(0, 0.25), (1, 0.25 + 0.5 * spread)] {
            let copy = heard(&out[side], 0, 7.0, 13.0);
            let wanted = 10.0 + reach * sine(phase + 0.05 * copy.ms / 1000.0);
            if (copy.ms - wanted).abs() * PER_MS > STILL_SAMPLES {
                wrong.push(format!("SPREAD {spread}, {}: wanted the copy at {wanted:.3} ms, got {:.3}", ["left", "right"][side], copy.ms));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted the right sweep SPREAD half-turns from the left, 12 ms against 12, 10 and 8 ms, got {wrong:#?}");
}

#[test]
fn width_scales_the_wets_sides_and_zero_makes_it_mono() {
    let input = {
        let [left, _] = noise(0.25);
        [left.clone(), left]
    };
    let energies = |width: f64| {
        let out = played(&wet_only(ChorusStage { width, ..ChorusStage::DEFAULT }), &input);
        let side: f64 = out[0].iter().zip(&out[1]).map(|(l, r)| (0.5 * f64::from(l - r)).powi(2)).sum();
        let mid: f64 = out[0].iter().zip(&out[1]).map(|(l, r)| (0.5 * f64::from(l + r)).powi(2)).sum();
        (side, mid, out)
    };
    let (narrow_side, _, narrow) = energies(0.0);
    let (side, mid, _) = energies(1.0);
    let (wide_side, wide_mid, _) = energies(1.5);
    assert!(narrow_side == 0.0 && first_frame_apart(&narrow[0], &narrow[1]).is_none(), "wanted WIDTH 0 to play the wet the same on both sides, got side energy {narrow_side:e}");
    assert!(side > 0.01 * mid, "wanted the default SPREAD to part the sides at WIDTH 100%, got side {side:.4} against mid {mid:.4}");
    let lift = wide_side / side;
    assert!((lift - 2.25).abs() < 1e-3 && (wide_mid / mid - 1.0).abs() < 1e-6, "wanted WIDTH 150% to lift the side 1.5 times, 2.25 in energy, and leave the mid, got {lift:.5} and {:.7}", wide_mid / mid);
}

#[test]
fn feedback_repeats_the_wet_at_multiples_of_center_up_to_a_bounded_share() {
    let mut wrong = Vec::new();
    for (label, base, most) in [("Standard", still(), FEEDBACK_MOST), ("Classic", ChorusStage { mode: ChorusMode::Classic, ..still() }, FEEDBACK_MOST), ("Ensemble", ChorusStage { mode: ChorusMode::Ensemble, spacing_ms: 0.0, ..still() }, ENSEMBLE_FEEDBACK_MOST)] {
        let mut last = 0.0;
        for amount in [0.0, 0.25, 0.5, 1.0] {
            let out = played(&chorus(ChorusStage { feedback: amount, center_ms: 10.0, ..base }), &click(40.0));
            let [first, second, third] = [10.0, 20.0, 30.0].map(|ms| copy_near(&out[0], ms).weight);
            let share = second / first;
            let wanted = most * amount.tanh();
            if (share - wanted).abs() > 0.01 * wanted.max(SILENT_WEIGHT) + SILENT_WEIGHT || (amount > 0.0 && ((third / second - wanted).abs() > 0.01 * wanted || share <= last)) {
                wrong.push(format!("{label} at AMOUNT {amount}: repeats weighed {first:.4}, {second:.5}, {third:.6}, a share of {share:.4}, wanted {wanted:.4}"));
            }
            last = share;
        }
    }
    assert!(wrong.is_empty(), "wanted each repeat at CENTER's multiples, AMOUNT feeding back 0.3 tanh(AMOUNT) of the copy, 0.15 in Ensemble, so 100% repeats at 0.228 and 0.114, got {wrong:#?}");
}

#[test]
fn filter_one_is_an_optional_resonant_twelve_db_high_pass_on_the_wet() {
    let filtered = |on: bool, q: f64, hz: f64| {
        let input = tones(&[(hz, TONE)], TONE_SECONDS);
        let stage = ChorusStage { filter1: LowCut { on, hz: SPLIT_HZ, q }, ..still() };
        level(&played(&wet_only(stage), &input)[0], hz) / level(&played(&wet_only(still()), &input)[0], hz)
    };
    let cuts: Vec<(f64, f64)> = [100.0, 250.0, 4000.0].into_iter().map(|hz| (hz, db(filtered(true, Filter::FLAT_Q, hz)))).collect();
    assert!(cuts[0].1 < -36.0 && cuts[1].1 < -21.0 && cuts[1].1 > -27.0 && cuts[2].1 > -0.3, "wanted FILTER 1 at 1 kHz to cut the wet 12 dB an octave, about -40 dB at 100 Hz, -24 at 250 and nothing at 4 kHz, got {cuts:?}");
    let peak = db(filtered(true, 4.0, SPLIT_HZ));
    assert!((11.0..13.0).contains(&peak), "wanted FILTER 1 at Q 4 to ring +12 dB at its 1 kHz cutoff, got {peak:+.2} dB");
    let input = tones(&[(100.0, TONE)], TONE_SECONDS);
    let resting = played(&chorus(ChorusStage { filter1: LowCut { on: false, hz: SPLIT_HZ, q: 4.0 }, ..ChorusStage::DEFAULT }), &input);
    assert!(first_frame_apart(&resting[0], &played(&chorus(ChorusStage::DEFAULT), &input)[0]).is_none(), "wanted FILTER 1 off, its cutoff and Q moved, to play as the default chorus");
    let dry = played(&chorus(ChorusStage { filter1: LowCut { on: true, hz: SPLIT_HZ, q: Filter::FLAT_Q }, ..still() }), &input);
    let kept = db(level(&dry[0], 100.0) / level(&input[0], 100.0));
    assert!(kept.abs() < 0.3, "wanted FILTER 1 to leave the dry whole, the 100 Hz input within 0.3 dB of itself, got {kept:+.2} dB");
}

#[test]
fn filter_two_low_passes_the_wet_and_again_on_each_pass_round_the_loop() {
    let darkened = |hz: f64| {
        let input = tones(&[(hz, TONE)], TONE_SECONDS);
        db(level(&played(&wet_only(ChorusStage { filter2: HighCut { hz: SPLIT_HZ }, ..still() }), &input)[0], hz) / level(&played(&wet_only(still()), &input)[0], hz))
    };
    let (low, high) = (darkened(250.0), darkened(4000.0));
    assert!(low > -0.5 && (-14.0..-10.0).contains(&high), "wanted FILTER 2 at 1 kHz to darken the wet 6 dB an octave, near 0 at 250 Hz and about -12 at 4 kHz, got {low:+.2} and {high:+.2} dB");
    let pass_loss = |hz: f64| {
        let out = played(&wet_only(ChorusStage { feedback: 1.0, center_ms: 10.0, filter2: HighCut { hz }, ..still() }), &click(40.0));
        let first = &out[0][frames_of(9.5)..frames_of(16.0)];
        let second = &out[0][frames_of(19.5)..frames_of(26.0)];
        let share = |samples: &[f32]| samples.iter().map(|&x| f64::from(x)).sum::<f64>();
        (bin(second, 4000.0) / bin(first, 4000.0)) / (share(second) / share(first))
    };
    let (open, dark) = (pass_loss(16_000.0), pass_loss(SPLIT_HZ));
    assert!(open > 0.9 && (0.2..0.3).contains(&dark), "wanted each pass round the loop to lose FILTER 2's 4 kHz cut again, about 0.24 at 1 kHz and none at 16 kHz, got {dark:.3} and {open:.3}");
}

#[test]
fn crossfade_trades_dry_for_wet_at_equal_power() {
    let mut wrong = Vec::new();
    let level = ChorusStage::DEFAULT.level;
    for wet in [0.0, 0.25, 0.5, 1.0] {
        for crossfade in [false, true] {
            let out = played(&Slot { wet, ..chorus(ChorusStage { crossfade, ..still() }) }, &click(30.0));
            let dry = heard(&out[0], 0, 0.0, 1.0).weight;
            let copy = copy_near(&out[0], 11.0).weight;
            let (dry_wanted, copy_wanted) = if crossfade { ((wet * FRAC_PI_2).cos(), level * (wet * FRAC_PI_2).sin()) } else { (1.0, level * wet) };
            if (dry - dry_wanted).abs() > WEIGHED || (copy - copy_wanted).abs() > WEIGHED {
                wrong.push(format!("WET {wet}, CROSSFADE {crossfade}: wanted dry {dry_wanted:.4} and copy {copy_wanted:.4}, got {dry:.4} and {copy:.4}"));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted CROSSFADE to trade dry for wet at equal power, cos and sin of WET, and without it the dry whole under WET's share of the copy, got {wrong:#?}");
}

#[test]
fn wet_zero_passes_the_input_bit_for_bit() {
    let input = noise(0.2);
    let busy = ChorusStage { mode: ChorusMode::Ensemble, dual: true, feedback: 1.0, filter1: LowCut { on: true, hz: 2000.0, q: 10.0 }, filter2: HighCut { hz: 500.0 }, width: 1.5, level: 1.2, ..ChorusStage::DEFAULT };
    let mut wrong = Vec::new();
    for crossfade in [false, true] {
        let stage = ChorusStage { crossfade, ..busy };
        let rows = [("the row's WET 0", Slot { wet: 0.0, ..chorus(stage) }), ("the band's WET 0", one_band(Band { wet: 0.0, stage, ..Band::DEFAULT }))];
        for (label, slot) in rows {
            let out = played(&slot, &input);
            if let Some(frame) = first_frame_apart(&out[0], &input[0]).or(first_frame_apart(&out[1], &input[1])) {
                wrong.push(format!("{label}, CROSSFADE {crossfade}: parted from the input at frame {frame}"));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted a chorus at WET 0 to pass its input bit for bit, got {wrong:?}");
}

#[test]
fn ensemble_spacing_sets_the_gap_between_its_three_taps() {
    let mut wrong = Vec::new();
    let level = ChorusStage::DEFAULT.level;
    for spacing in [ChorusStage::DEFAULT.spacing_ms, 1.5, ChorusStage::MAX_SPACING_MS] {
        let out = played(&chorus(ChorusStage { mode: ChorusMode::Ensemble, spacing_ms: spacing, ..still() }), &click(30.0));
        for ms in [11.0 - spacing, 11.0, 11.0 + spacing] {
            let copy = heard(&out[0], 0, ms - 0.4, ms + 0.4);
            if (copy.weight - level / 3.0).abs() > WEIGHED || (copy.ms - ms).abs() * PER_MS > STILL_SAMPLES {
                wrong.push(format!("SPACING {spacing}: wanted a tap at {ms} ms weighing {:.4}, got {:.4} at {:.4} ms", level / 3.0, copy.weight, copy.ms));
            }
        }
    }
    let out = played(&chorus(ChorusStage { mode: ChorusMode::Ensemble, spacing_ms: 0.0, ..still() }), &click(30.0));
    let together = copy_near(&out[0], 11.0);
    if (together.weight - level).abs() > WEIGHED {
        wrong.push(format!("SPACING 0: wanted the three taps as one at 11 ms weighing {level}, got {:.4}", together.weight));
    }
    assert!(wrong.is_empty(), "wanted Ensemble's three taps SPACING apart around CENTER, each a third of LEVEL, got {wrong:#?}");
}

#[test]
fn ensemble_fast_mixes_a_fast_sine_at_ratio_times_rate_never_below_floor() {
    let reach = reach_ms(0.2, ENSEMBLE_SWING_MS, 6.0);
    let mut wrong = Vec::new();
    let cases = [(1.0, 0.5, 10.0, 0.0, 5.0), (1.0, 0.5, 4.0, 0.0, 2.0), (1.0, 0.5, 4.0, 6.0, 6.0), (1.0, 1.0, 3.0, 0.0, 3.0), (ChorusStage::DEFAULT.fast_mix, 0.5, 10.0, 6.0, 6.0), (0.0, 0.5, 10.0, 6.0, 6.0)];
    for (fast, rate, ratio, floor, fast_hz) in cases {
        let stage = ChorusStage { mode: ChorusMode::Ensemble, spacing_ms: ChorusStage::MAX_SPACING_MS, depth: 0.2, rate_hz: rate, fast_mix: fast, fast_ratio: ratio, fast_floor_hz: floor, ..ChorusStage::DEFAULT };
        let slot = chorus(stage);
        for (tap, middle) in [(0, 6.0), (1, 11.0), (2, 16.0)] {
            let turn = f64::from(tap) / 3.0;
            let found = swept(&slot, BPM, middle - 1.5, middle + 1.5);
            let (miss, at, ms) = worst_miss(&found, |seconds| middle + reach * ((1.0 - fast) * triangle(turn + rate * seconds) + fast * sine(turn + fast_hz * seconds)));
            if miss > SWEPT_SAMPLES {
                wrong.push(format!("FAST {fast}, RATE {rate}, RATIO {ratio}, FLOOR {floor}, tap {tap}: the copy at {at:.3} s read {ms:.3} ms, {miss:.2} samples off a {fast_hz} Hz fast sine"));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted each Ensemble tap, a third of a turn apart, swept by FAST's share of a sine at RATIO times RATE, never under FLOOR, and the rest of SHAPE's wave at RATE, got {wrong:#?}");
}

#[test]
fn the_far_tap_reads_a_second_copy_at_its_delay_and_phase() {
    let reach = reach_ms(0.4, SWING_MS, 10.0);
    let mut wrong = Vec::new();
    for far_phase in [0.0, 0.25, ChorusStage::DEFAULT.far_phase, 0.75] {
        let stage = ChorusStage { far_center_ms: 30.0, far_phase, shape: ChorusShape::Sine, rate_hz: 0.05, depth: 0.4, center_ms: 10.0, ..ChorusStage::DEFAULT };
        let out = played(&chorus(stage), &click(40.0));
        let near = heard(&out[0], 0, 7.0, 13.0);
        let far = heard(&out[0], 0, 27.0, 33.0);
        let (near_wanted, far_wanted) = (10.0 + reach * sine(0.05 * near.ms / 1000.0), 30.0 + reach * sine(far_phase + 0.05 * far.ms / 1000.0));
        if (near.ms - near_wanted).abs() * PER_MS > STILL_SAMPLES || (far.ms - far_wanted).abs() * PER_MS > STILL_SAMPLES {
            wrong.push(format!("PHASE {far_phase}: wanted taps at {near_wanted:.3} and {far_wanted:.3} ms, got {:.3} and {:.3}", near.ms, far.ms));
        }
    }
    assert!(wrong.is_empty(), "wanted SECOND TAP DELAY to read a second copy round 30 ms on the same LFO, its PHASE ahead of the first, got {wrong:#?}");
}

#[test]
fn each_mode_specific_chorus_control_is_offered_exactly_where_it_moves_the_sound() {
    let states: [(&str, ChorusMode, bool, f64, f64); 9] = [
        ("Standard", ChorusMode::Standard, false, 0.0, 0.3),
        ("Standard DUAL", ChorusMode::Standard, true, 0.0, 0.3),
        ("Standard far tap", ChorusMode::Standard, false, 20.0, 0.3),
        ("Standard DUAL and far tap", ChorusMode::Standard, true, 20.0, 0.3),
        ("Classic", ChorusMode::Classic, false, 0.0, 0.3),
        ("Ensemble", ChorusMode::Ensemble, false, 0.0, 0.3),
        ("Ensemble at FAST 0", ChorusMode::Ensemble, false, 0.0, 0.0),
        ("Ensemble DUAL", ChorusMode::Ensemble, true, 0.0, 0.3),
        ("Ensemble DUAL and far delay", ChorusMode::Ensemble, true, 20.0, 0.3),
    ];
    type Moved = fn(&mut ChorusStage);
    type Shown = fn(bool, bool, f64, f64) -> bool;
    let controls: [(&str, Moved, Shown); 10] = [
        ("FAST", |s| s.fast_mix = if s.fast_mix > 0.5 { 0.1 } else { 0.9 }, |ensemble, dual, _, _| ensemble && !dual),
        ("FAST RATIO", |s| s.fast_ratio = 20.0, |ensemble, dual, _, fast| ensemble && !dual && fast > 0.0),
        ("FAST FLOOR", |s| s.fast_floor_hz = 15.0, |ensemble, dual, _, fast| ensemble && !dual && fast > 0.0),
        ("SPACING", |s| s.spacing_ms = 1.0, |ensemble, _, _, _| ensemble),
        ("DUAL RATIO", |s| s.dual_ratio = 2.5, |ensemble, dual, far, _| dual && (ensemble || far == 0.0)),
        ("DUAL LAG", |s| s.dual_lag = 0.5, |ensemble, dual, far, _| dual && (ensemble || far == 0.0)),
        ("FAR CENTER", |s| s.far_center_ms = if s.far_center_ms > 0.0 { 45.0 } else { 20.0 }, |ensemble, _, _, _| !ensemble),
        ("FAR PHASE", |s| s.far_phase = 0.1, |ensemble, _, far, _| !ensemble && far > 0.0),
        ("PAIR LEVEL", |s| s.pair_level = 0.3, |ensemble, dual, far, _| dual || (!ensemble && far > 0.0)),
        ("DUAL", |s| s.dual = !s.dual, |ensemble, _, far, _| ensemble || far == 0.0),
    ];
    let input = noise(NOISE_SECONDS);
    let mut wrong = Vec::new();
    for (label, mode, dual, far, fast) in states {
        let stage = ChorusStage { mode, dual, far_center_ms: far, fast_mix: fast, ..ChorusStage::DEFAULT };
        let slot = chorus(stage);
        let before = played(&slot, &input);
        for (name, moved, shown) in controls {
            let mut other = stage;
            moved(&mut other);
            let after = played(&chorus(other), &input);
            let acts = first_frame_apart(&before[0], &after[0]).or(first_frame_apart(&before[1], &after[1])).is_some();
            let wanted = shown(mode == ChorusMode::Ensemble, dual, far, fast);
            let is_offered = offered(&slot, name);
            if is_offered != wanted || acts != wanted {
                wrong.push(format!("{label}: {name} offered {is_offered}, moves the sound {acts}, wanted both {wanted}"));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted each mode-specific chorus control offered on the face exactly where turning it moves the sound, got {wrong:#?}");
}

#[test]
fn an_on_band_choruses_its_own_range_and_an_off_band_passes_its_range_untouched() {
    let input = tones(&[(LOW_HZ, BAND_TONE), (HIGH_HZ, BAND_TONE)], 0.6);
    let mut wrong = Vec::new();
    for (label, low, high, low_gone, high_gone) in [("low band silenced, high off", silencing(), off(), true, false), ("low off, high band silenced", off(), silencing(), false, true), ("both off", off(), off(), false, false)] {
        let got = band_levels(&two_bands(low, high, SPLIT_HZ), &input, &[LOW_HZ, HIGH_HZ]);
        for (db, gone, hz) in [(got[0], low_gone, LOW_HZ), (got[1], high_gone, HIGH_HZ)] {
            if (gone && db > GONE_DB) || (!gone && db.abs() > KEPT_DB) {
                wrong.push(format!("{label}: {hz} Hz at {db:+.2} dB, wanted {}", if gone { "gone" } else { "kept" }));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted a band whose chorus plays only copies at LEVEL 0 to silence its own range, split at 1 kHz, and a band turned off to pass its range whole, got {wrong:#?}");
}

#[test]
fn mute_silences_a_bands_range_and_solo_hears_its_band_alone() {
    let input = tones(&[(LOW_HZ, BAND_TONE), (HIGH_HZ, BAND_TONE)], 0.6);
    let mut wrong = Vec::new();
    let cases = [
        ("low muted", Band { mute: true, ..off() }, off(), [true, false]),
        ("high muted", off(), Band { mute: true, ..off() }, [false, true]),
        ("low soloed", Band { solo: true, ..off() }, off(), [false, true]),
        ("high soloed", off(), Band { solo: true, ..off() }, [true, false]),
        ("both soloed", Band { solo: true, ..off() }, Band { solo: true, ..off() }, [false, false]),
    ];
    for (label, low, high, gone) in cases {
        let got = band_levels(&two_bands(low, high, SPLIT_HZ), &input, &[LOW_HZ, HIGH_HZ]);
        for ((db, gone), hz) in got.iter().zip(gone).zip([LOW_HZ, HIGH_HZ]) {
            if (gone && *db > GONE_DB) || (!gone && db.abs() > KEPT_DB) {
                wrong.push(format!("{label}: {hz} Hz at {db:+.2} dB, wanted {}", if gone { "gone" } else { "kept" }));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted MUTE to silence its band's range and SOLO to hear only the soloed bands, got {wrong:#?}");
}

#[test]
fn the_crossover_decides_which_band_a_tone_lands_in() {
    let hz = 2000.0;
    let input = tones(&[(hz, BAND_TONE)], 0.6);
    let below = band_levels(&two_bands(silencing(), off(), 500.0), &input, &[hz])[0];
    let above = band_levels(&two_bands(silencing(), off(), 8000.0), &input, &[hz])[0];
    assert!(below.abs() < KEPT_DB && above < GONE_DB, "wanted a {hz} Hz tone kept by the high band with the crossover at 500 Hz, {below:+.2} dB, and silenced by the low band's chorus with it at 8 kHz, {above:+.2} dB");
}

#[test]
fn band_input_output_and_wet_set_a_bands_level_and_mix() {
    let input = tones(&[(LOW_HZ, BAND_TONE), (HIGH_HZ, BAND_TONE)], 0.6);
    let unity = ChorusStage { crossfade: true, level: 1.0, ..still() };
    let mut wrong = Vec::new();
    let cases = [
        ("at rest", Band { stage: unity, ..Band::DEFAULT }, 0.0),
        ("INPUT -6", Band { input_db: -6.0, stage: unity, ..Band::DEFAULT }, -6.0),
        ("OUTPUT -12", Band { output_db: -12.0, stage: unity, ..Band::DEFAULT }, -12.0),
        ("INPUT +6, OUTPUT -6", Band { input_db: 6.0, output_db: -6.0, stage: unity, ..Band::DEFAULT }, 0.0),
        ("WET 50% of copies at LEVEL 0", Band { wet: 0.5, ..silencing() }, db((0.5 * FRAC_PI_2).cos())),
        ("WET 0 of copies at LEVEL 0", Band { wet: 0.0, ..silencing() }, 0.0),
        ("off at INPUT -12", Band { on: false, input_db: -12.0, stage: unity, ..Band::DEFAULT }, 0.0),
    ];
    for (label, low, wanted) in cases {
        let got = band_levels(&two_bands(low, off(), SPLIT_HZ), &input, &[LOW_HZ, HIGH_HZ]);
        if (got[0] - wanted).abs() > LEVEL_DB || got[1].abs() > KEPT_DB {
            wrong.push(format!("{label}: {LOW_HZ} Hz at {:+.2} dB, wanted {wanted:+.2}; {HIGH_HZ} Hz at {:+.2}", got[0], got[1]));
        }
    }
    assert!(wrong.is_empty(), "wanted a band's INPUT and OUTPUT to set its range's level and its WET its share of the chorus, the other band untouched, got {wrong:#?}");
}

#[test]
fn an_old_motion_chorus_band_converts_with_the_shape_and_level_it_played() {
    let cases: [(&str, ChorusMode, ChorusShape, f64); 10] = [
        ("{}", ChorusMode::Standard, ChorusShape::Triangle, 0.85),
        (r#"{"mode":"classic"}"#, ChorusMode::Classic, ChorusShape::Sine, 0.85),
        (r#"{"dual":true}"#, ChorusMode::Standard, ChorusShape::Sine, 0.85),
        (r#"{"dual":true,"farCenterMs":20}"#, ChorusMode::Standard, ChorusShape::Triangle, 0.85),
        (r#"{"mode":"ensemble"}"#, ChorusMode::Ensemble, ChorusShape::Triangle, 1.2),
        (r#"{"mode":"ensemble","dual":true,"farCenterMs":20}"#, ChorusMode::Ensemble, ChorusShape::Sine, 1.2),
        (r#"{"crossfade":true}"#, ChorusMode::Standard, ChorusShape::Triangle, 1.0),
        (r#"{"mode":"ensemble","crossfade":true}"#, ChorusMode::Ensemble, ChorusShape::Triangle, 1.0),
        (r#"{"mode":"classic","crossfade":true}"#, ChorusMode::Classic, ChorusShape::Sine, 1.0),
        (r#"{"mode":"vintage"}"#, ChorusMode::Standard, ChorusShape::Triangle, 0.85),
    ];
    let mut wrong = Vec::new();
    for (saved, mode, shape, level) in cases {
        let text = format!(r#"{{"kind":"motion","bandCount":2,"crossoversHz":[300,3000,9000],"bands":[{{"mode":"chorus","wet":0.4,"inputDb":-3,"chorus":{saved}}},{{"mode":"chorus","solo":true}}]}}"#);
        let slot = opened(&text);
        let Params::Chorus(bands) = slot.params else { unreachable!() };
        let stage = bands.bands[0].stage;
        let carried = (bands.band_count, bands.crossovers_hz, bands.bands[0].on, bands.bands[0].wet, bands.bands[0].input_db, bands.bands[1].on, bands.bands[1].solo);
        if (stage.mode, stage.shape, stage.level) != (mode, shape, level) || carried != (2, [300.0, 3000.0, 9000.0], true, 0.4, -3.0, true, true) {
            wrong.push(format!("{saved}: opened as {:?}, {:?}, LEVEL {}, carrying {carried:?}", stage.mode, stage.shape, stage.level));
        }
    }
    assert!(wrong.is_empty(), "wanted an old Motion chorus band to open as a Chorus band with SHAPE Sine where Classic or DUAL was heard, LEVEL 1 under CROSSFADE and 1.2 in Ensemble, and its band count, crossovers and band keys kept, got {wrong:#?}");
}

#[test]
fn an_old_crossfade_or_ensemble_chorus_plays_its_copies_at_the_level_it_always_had() {
    let crossfaded = opened(r#"{"kind":"motion","bandCount":1,"bands":[{"mode":"chorus","chorus":{"crossfade":true,"depth":0}}]}"#);
    let out = played(&crossfaded, &click(30.0));
    let copy = copy_near(&out[0], 11.0);
    assert!((copy.weight - 1.0).abs() < WEIGHED, "wanted an old crossfaded chorus to play its copy at full level, got {:.4}", copy.weight);
    let ensemble = opened(r#"{"kind":"motion","bandCount":1,"bands":[{"mode":"chorus","chorus":{"mode":"ensemble","depth":0}}]}"#);
    let out = played(&ensemble, &click(30.0));
    let taps: Vec<f64> = [8.0, 11.0, 14.0].into_iter().map(|ms| heard(&out[0], 0, ms - 0.4, ms + 0.4).weight).collect();
    assert!(taps.iter().all(|weight| (weight - 0.4).abs() < WEIGHED), "wanted an old Ensemble chorus to play its three taps at 3 ms spacing each a third of 120%, got {taps:?}");
}
