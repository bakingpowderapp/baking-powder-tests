use bp::arp::Arp;
use bp::division::{Division, LABELS};
use bp::face::{Faced, View};
use bp::fx::params::bands::{Band, Bands};
use bp::fx::params::{FreakSlope, PhaserStage, Routing, phaser};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::{Project, Row};
use bp::schema::Fields;
use std::f64::consts::{PI, TAU};
use support::{BLOCK, LEVEL, SAMPLE_RATE, amplitude, banded, core, midi, one_band, one_stage, worst_delta};

type Stereo = [Vec<f32>; 2];

const BPM: f64 = 120.0;
const SLOW_BPM: f64 = 90.0;
const LOW_RATE: f64 = 32_000.0;
const IR_FRAMES: usize = 1 << 16;
const FADE_CLEAR: usize = 2048;
const GRID: usize = 1500;
const LOW_HZ: f64 = 20.0;
const HIGH_HZ: f64 = 20_000.0;
const REFINE_STEPS: usize = 48;
const NOTCH_DB: f64 = -30.0;
const DEEP_DB: f64 = -40.0;
const FLAT_DB: f64 = 0.01;
const NOTCH_TOLERANCE: f64 = 0.01;
const PROBE_HZ: f64 = 800.0;
const PROBE_WINDOW: usize = 240;
const LOW_PROBE_HZ: f64 = 100.0;
const HIGH_PROBE_HZ: f64 = 8000.0;
const LIMIT_WINDOW_SECONDS: f64 = 0.01;
const PROBE_LEVEL: f64 = 0.25;
const SKIP_SECONDS: f64 = 0.1;
const TRACK_OCTAVES: f64 = 0.02;
const LIMIT_SHARE: f64 = 0.02;
const LAG_RADIANS: f64 = 0.02;
const TOP_LAG: f64 = 0.5;
const PERIOD_SHARE: f64 = 0.005;
const TONE_SECONDS: f64 = 0.5;
const TONE_LEVEL: f64 = 0.25;
const LOW_TONE_HZ: f64 = 200.0;
const HIGH_TONE_HZ: f64 = 5000.0;
const MIDDLE_TONE_HZ: f64 = 2000.0;
const SPLIT_HZ: [f64; 3] = [1000.0, 5000.0, 10_000.0];
const LOW_SPLIT_HZ: [f64; 3] = [500.0, 5000.0, 10_000.0];
const HIGH_SPLIT_HZ: [f64; 3] = [8000.0, 12_000.0, 16_000.0];
const KEPT_DB: f64 = 0.1;
const GONE_DB: f64 = 40.0;
const NOTCHED_DB: f64 = 30.0;
const LEAKED_DB: f64 = 40.0;
const BAND_TRIM_DB: f64 = -12.0;
const TRIM_TOLERANCE_DB: f64 = 0.1;
const HALF_DEPTH_DB: f64 = -6.020_599_913_28;
const CAP_KNEE_DB: f64 = 18.0;
const CAP_TOP_DB: f64 = 24.0;
const SILENT_DELTA: f32 = 1e-6;
const MOVED_DELTA: f32 = 1e-2;
const NOISE_SECONDS: f64 = 0.5;
const SEED: u64 = 0x5EED_0005_0000_0001;
const CELLS_PER_BAND: usize = 30;
const BANDS: usize = 4;
const VIEW_ONE: View = View { page: 0, tray: None };
const GONE_CONTROLS: [&str; 6] = ["SHAPE", "RIGHT OFFSET", "VINTAGE", "DRIVE", "WIDTH", "DRY"];
const GONE_KEYS: [&str; 6] = ["shape", "rightOffsetOctaves", "vintage", "driveTimes", "width", "dry"];
const BAND_NAMES: [&str; 4] = ["PHASER 1", "PHASER 2", "PHASER 3", "PHASER 4"];

fn clock(rate: f64, bpm: f64, anchor: f64, done: usize) -> Clock {
    Clock { sample_rate: rate, bpm, beat: Some(Beat { anchor, since: done as i64, frames_per_beat: rate * 60.0 / bpm }) }
}

fn played_at(slot: &Slot, input: &Stereo, rate: f64, bpm: f64, anchor: f64) -> Stereo {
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
    played_at(slot, input, SAMPLE_RATE, BPM, 0.0)
}

fn mono(samples: Vec<f32>) -> Stereo {
    [samples.clone(), samples]
}

fn noise(seconds: f64) -> Stereo {
    let mut state = SEED;
    let left: Vec<f32> = (0..(seconds * SAMPLE_RATE) as usize)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 11) as f64 / (1u64 << 53) as f64 - 0.5) as f32
        })
        .collect();
    mono(left)
}

fn tones(hz: &[f64], seconds: f64, rate: f64, level: f64) -> Stereo {
    let frames = (seconds * rate) as usize;
    mono((0..frames).map(|n| hz.iter().map(|hz| level * (TAU * hz * n as f64 / rate).cos()).sum::<f64>() as f32).collect())
}

fn held(center_hz: f64, stages: usize) -> PhaserStage {
    PhaserStage { depth_octaves: 0.0, feedback: 0.0, center_hz, stages, ..PhaserStage::DEFAULT }
}

fn response(slot: &Slot) -> Vec<f32> {
    let mut input = vec![0.0; FADE_CLEAR + IR_FRAMES];
    input[FADE_CLEAR] = 1.0;
    played(slot, &mono(input))[0][FADE_CLEAR..].to_vec()
}

fn gain_db(ir: &[f32], hz: f64) -> f64 {
    let w = TAU * hz / SAMPLE_RATE;
    let (step_cos, step_sin) = (w.cos(), w.sin());
    let (mut cos, mut sin, mut re, mut im) = (1.0, 0.0, 0.0, 0.0);
    for &sample in ir {
        re += f64::from(sample) * cos;
        im -= f64::from(sample) * sin;
        (cos, sin) = (cos * step_cos - sin * step_sin, sin * step_cos + cos * step_sin);
    }
    20.0 * re.hypot(im).max(1e-30).log10()
}

fn grid() -> Vec<f64> {
    (0..GRID).map(|i| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(i as f64 / (GRID - 1) as f64)).collect()
}

fn deepest_between(ir: &[f32], low: f64, high: f64) -> (f64, f64) {
    let golden = (5f64.sqrt() - 1.0) / 2.0;
    let (mut a, mut b) = (low.ln(), high.ln());
    let (mut c, mut d) = (b - golden * (b - a), a + golden * (b - a));
    let (mut at_c, mut at_d) = (gain_db(ir, c.exp()), gain_db(ir, d.exp()));
    for _ in 0..REFINE_STEPS {
        if at_c < at_d {
            (b, d, at_d) = (d, c, at_c);
            c = b - golden * (b - a);
            at_c = gain_db(ir, c.exp());
        } else {
            (a, c, at_c) = (c, d, at_d);
            d = a + golden * (b - a);
            at_d = gain_db(ir, d.exp());
        }
    }
    let middle = (0.5 * (a + b)).exp();
    (middle, gain_db(ir, middle))
}

fn scan(ir: &[f32]) -> Vec<(f64, f64)> {
    grid().into_iter().map(|hz| (hz, gain_db(ir, hz))).collect()
}

fn notches(ir: &[f32]) -> Vec<(f64, f64)> {
    let scanned = scan(ir);
    scanned.windows(3).filter(|w| w[1].1 < w[0].1 && w[1].1 <= w[2].1).map(|w| deepest_between(ir, w[0].0, w[2].0)).filter(|(_, db)| *db < NOTCH_DB).collect()
}

fn loudest(ir: &[f32], low: f64, high: f64) -> (f64, f64) {
    scan(ir).into_iter().filter(|(hz, _)| (low..=high).contains(hz)).fold((0.0, f64::NEG_INFINITY), |best, at| if at.1 > best.1 { at } else { best })
}

fn tan_of(hz: f64, rate: f64) -> f64 {
    (PI * hz / rate).tan()
}

fn stacked(center: f64, stages: usize) -> Vec<f64> {
    let t0 = tan_of(center, SAMPLE_RATE);
    (0..stages / 2).map(|k| SAMPLE_RATE / PI * (t0 * ((2 * k + 1) as f64 * PI / (2 * stages) as f64).tan()).atan()).collect()
}

fn phase_through(hz: f64, stage_hz: &[f64], rate: f64) -> f64 {
    stage_hz.iter().map(|stage| 2.0 * (tan_of(hz, rate) / tan_of(*stage, rate)).atan()).sum()
}

fn spread_notches(center: f64, stages: usize, octaves: f64) -> Vec<f64> {
    let lowest = -0.5 * (stages - 1) as f64 * octaves;
    let stage_hz: Vec<f64> = (0..stages).map(|k| (center * (lowest + k as f64 * octaves).exp2()).clamp(PhaserStage::MAX_FLOOR_HZ, PhaserStage::CEILING_HZ)).collect();
    (0..stages / 2)
        .map(|m| {
            let target = (2 * m + 1) as f64 * PI;
            let (mut low, mut high) = (1.0f64.ln(), (SAMPLE_RATE / 2.0 - 1.0).ln());
            for _ in 0..80 {
                let middle = 0.5 * (low + high);
                if phase_through(middle.exp(), &stage_hz, SAMPLE_RATE) < target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            (0.5 * (low + high)).exp()
        })
        .collect()
}

fn assert_notches_at(found: &[(f64, f64)], wanted: &[f64], what: &str) {
    let hz: Vec<f64> = found.iter().map(|(hz, _)| *hz).collect();
    assert_eq!(found.len(), wanted.len(), "{what}: wanted {} notches deeper than {NOTCH_DB} dB at {wanted:.1?} Hz, found {} at {hz:.1?} Hz", wanted.len(), found.len());
    for ((got, db), want) in found.iter().zip(wanted) {
        assert!((got / want - 1.0).abs() < NOTCH_TOLERANCE, "{what}: wanted a notch at {want:.1} Hz, found one at {got:.1} Hz ({db:.1} dB) among {hz:.1?}");
        assert!(*db < DEEP_DB, "{what}: wanted the notch at {got:.1} Hz deeper than {DEEP_DB} dB, got {db:.1} dB");
    }
}

fn lags(out: &[f32], probe_hz: f64, rate: f64, window: usize) -> Vec<(f64, f64)> {
    let w = TAU * probe_hz / rate;
    out.chunks_exact(window)
        .enumerate()
        .map(|(k, chunk)| {
            let start = k * window;
            let (mut i, mut q) = (0.0, 0.0);
            for (n, &y) in chunk.iter().enumerate() {
                let angle = w * (start + n) as f64;
                i += f64::from(y) * angle.cos();
                q += f64::from(y) * angle.sin();
            }
            ((start as f64 + (window - 1) as f64 / 2.0) / rate, q.atan2(i).rem_euclid(TAU))
        })
        .filter(|(seconds, _)| *seconds > SKIP_SECONDS)
        .collect()
}

fn two_stage_hz(lag: f64, probe_hz: f64, rate: f64) -> f64 {
    rate / PI * (tan_of(probe_hz, rate) / (lag / 4.0).tan()).atan()
}

fn tracker(stage: PhaserStage) -> PhaserStage {
    PhaserStage { stages: 2, feedback: 0.0, blend: 1.0, stage_spread: 0.0, ..stage }
}

fn tracked_at(stage: PhaserStage, seconds: f64, bpm: f64, anchor: f64) -> [Vec<(f64, f64)>; 2] {
    let out = played_at(&one_stage(tracker(stage)), &tones(&[PROBE_HZ], seconds, SAMPLE_RATE, PROBE_LEVEL), SAMPLE_RATE, bpm, anchor);
    out.map(|side| lags(&side, PROBE_HZ, SAMPLE_RATE, PROBE_WINDOW).into_iter().map(|(at, lag)| (at, two_stage_hz(lag, PROBE_HZ, SAMPLE_RATE))).collect())
}

fn tracked(stage: PhaserStage, seconds: f64) -> [Vec<(f64, f64)>; 2] {
    tracked_at(stage, seconds, BPM, 0.0)
}

fn modelled(stage: &PhaserStage, rate_hz: f64, phase: f64, seconds: f64) -> f64 {
    stage.center_hz * ((TAU * (phase + rate_hz * seconds)).sin() * 0.5 * stage.depth_octaves).exp2()
}

fn worst_octaves(track: &[(f64, f64)], stage: &PhaserStage, rate_hz: f64, phase: f64) -> (f64, f64, f64, f64) {
    track.iter().map(|&(at, hz)| (at, hz, modelled(stage, rate_hz, phase, at))).map(|(at, hz, want)| ((hz / want).log2().abs(), at, hz, want)).fold((0.0, 0.0, 0.0, 0.0), |worst, at| if at.0 > worst.0 { at } else { worst })
}

fn assert_follows(track: &[(f64, f64)], stage: &PhaserStage, rate_hz: f64, phase: f64, what: &str) {
    let (off, at, hz, want) = worst_octaves(track, stage, rate_hz, phase);
    assert!(off < TRACK_OCTAVES, "{what}: wanted the stages at {} Hz x 2^({} / 2 x sin(2 pi ({phase} + {rate_hz} t))) within {TRACK_OCTAVES} octave, at {at:.3} s they sat at {hz:.1} Hz against {want:.1} Hz, {off:.3} octave off", stage.center_hz, stage.depth_octaves);
}

fn period(track: &[(f64, f64)], center: f64) -> f64 {
    let rises: Vec<f64> = track
        .windows(2)
        .filter_map(|pair| {
            let (a, b) = ((pair[0].1 / center).log2(), (pair[1].1 / center).log2());
            (a < 0.0 && b >= 0.0).then(|| pair[0].0 + (pair[1].0 - pair[0].0) * a / (a - b))
        })
        .collect();
    assert!(rises.len() >= 3, "wanted at least three rises through {center} Hz to time the sweep, got {rises:?}");
    (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f64
}

struct Limits {
    lowest: f64,
    highest: f64,
    bottom_lag: f64,
    top_lag: f64,
}

fn limits_at(stage: PhaserStage, rate: f64) -> Limits {
    let window = (LIMIT_WINDOW_SECONDS * rate).round() as usize;
    let cycle = 1.0 / stage.rate_hz + 2.0 * SKIP_SECONDS;
    let out = played_at(&one_stage(PhaserStage { feedback: 0.0, blend: 1.0, ..stage }), &tones(&[LOW_PROBE_HZ, HIGH_PROBE_HZ], cycle, rate, PROBE_LEVEL), rate, BPM, 0.0);
    let low = lags(&out[0], LOW_PROBE_HZ, rate, window);
    let high = lags(&out[0], HIGH_PROBE_HZ, rate, window);
    let bottom: Vec<f64> = low.iter().map(|(_, lag)| *lag).filter(|lag| *lag > PI).collect();
    let top: Vec<f64> = low.iter().zip(&high).filter(|((_, low), _)| *low < TOP_LAG).map(|(_, (_, high))| *high).collect();
    assert!(!bottom.is_empty() && !top.is_empty(), "wanted the sweep to reach both under {LOW_PROBE_HZ} Hz and over {HIGH_PROBE_HZ} Hz, got {} low and {} high windows", bottom.len(), top.len());
    let bottom_lag = bottom.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let top_lag = top.iter().copied().fold(f64::INFINITY, f64::min);
    Limits { lowest: two_stage_hz(bottom_lag, LOW_PROBE_HZ, rate), highest: two_stage_hz(top_lag, HIGH_PROBE_HZ, rate), bottom_lag, top_lag }
}

fn deep(stage: PhaserStage) -> PhaserStage {
    PhaserStage { stages: 2, depth_octaves: PhaserStage::MAX_DEPTH_OCTAVES, rate_hz: 0.5, spread: 0.0, ..stage }
}

fn assert_limits(limits: &Limits, floor: f64, ceiling: f64, what: &str) {
    assert!((limits.lowest / floor - 1.0).abs() < LIMIT_SHARE, "{what}: wanted a {} octave sweep to bottom out at {floor} Hz, it reached {:.2} Hz", PhaserStage::MAX_DEPTH_OCTAVES, limits.lowest);
    assert!((limits.highest / ceiling - 1.0).abs() < LIMIT_SHARE, "{what}: wanted a {} octave sweep to top out at {ceiling} Hz, it reached {:.1} Hz", PhaserStage::MAX_DEPTH_OCTAVES, limits.highest);
}

fn manual() -> Json {
    let mut fields = Fields::new();
    Slot::manual(Kind::Phaser, &mut fields);
    fields.into_json()
}

fn band_manual(manual: &Json) -> &Json {
    match manual.get("bands").and_then(Json::as_array) {
        Some([_, band]) => band,
        _ => panic!("wanted the manual's bands as a line and one band's keys, got {}", manual.write()),
    }
}

fn keys(json: &Json) -> Vec<&str> {
    match json {
        Json::Object(fields) => fields.iter().map(|(key, _)| key.as_str()).collect(),
        other => panic!("wanted an object of keys, got {}", other.write()),
    }
}

fn phaser_of(slot: &Slot) -> Bands<PhaserStage> {
    match slot.params {
        Params::Phaser(bands) => bands,
        other => panic!("wanted a Phaser row, got {other:?}"),
    }
}

fn opened(text: &str) -> Slot {
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {text} to parse"));
    Slot::from_json(&json).unwrap_or_else(|| panic!("wanted {text} to open as a row"))
}

fn level_db(out: &Stereo, hz: f64) -> f64 {
    let tail = &out[0][out[0].len() / 2..];
    20.0 * amplitude(tail, hz).log10()
}

fn split(crossovers: [f64; 3], bands: [Band<PhaserStage>; 2]) -> Slot {
    let mut all = Bands { band_count: 2, crossovers_hz: crossovers, ..Bands::DEFAULT };
    all.bands[..2].copy_from_slice(&bands);
    banded(all)
}

fn passing() -> Band<PhaserStage> {
    Band { stage: PhaserStage { blend: 0.0, ..held(800.0, 4) }, ..Band::DEFAULT }
}

fn notching(center: f64) -> Band<PhaserStage> {
    Band { stage: held(center, 2), ..Band::DEFAULT }
}

fn off() -> Band<PhaserStage> {
    Band { on: false, ..passing() }
}

fn two_tones() -> Stereo {
    tones(&[LOW_TONE_HZ, HIGH_TONE_HZ], TONE_SECONDS, SAMPLE_RATE, TONE_LEVEL)
}

fn heard_tones(slot: &Slot) -> (f64, f64) {
    let out = played(slot, &two_tones());
    (level_db(&out, LOW_TONE_HZ), level_db(&out, HIGH_TONE_HZ))
}

fn reference_tones() -> (f64, f64) {
    heard_tones(&split(SPLIT_HZ, [off(), off()]))
}

fn centre_of(slot: &Slot, band: &str, name: &str, view: View) -> (i32, i32) {
    let rect = slot.automated_rect(band, name, view).unwrap_or_else(|| panic!("wanted {band} {name} on the band's view"));
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

fn offered(slot: &Slot, band: &str, name: &str) -> bool {
    let (x, y) = centre_of(slot, band, name, VIEW_ONE);
    slot.armable_at(x, y, VIEW_ONE) == Some((band, name))
}

fn motion(text: &str) -> Vec<Row> {
    Row::defaults_from_json(&json::parse(text).unwrap_or_else(|| panic!("wanted {text} to parse")))
}

fn phaser_row(rows: &[Row]) -> Bands<PhaserStage> {
    let found: Vec<Bands<PhaserStage>> = rows.iter().filter_map(|row| if let Row::Effect(slot) = row { (slot.kind() == Kind::Phaser).then(|| phaser_of(slot)) } else { None }).collect();
    match found.as_slice() {
        [one] => *one,
        _ => panic!("wanted one Phaser row among {rows:?}"),
    }
}

fn bare() -> Json {
    json::parse(r#"{"kind":"phaser"}"#).expect("wanted the bare row to parse")
}

fn with_first_row(song: Json, row: Json) -> Json {
    let Json::Object(mut fields) = song else { panic!("wanted the song saved as an object") };
    let tracks = fields.iter_mut().find(|(key, _)| key == "tracks").map(|(_, tracks)| tracks);
    let Some(Json::Array(tracks)) = tracks else { panic!("wanted the song's tracks") };
    let Some(Json::Object(track)) = tracks.first_mut() else { panic!("wanted the song's first track") };
    let rack = track.iter_mut().find(|(key, _)| key == "rack").map(|(_, rack)| rack);
    let Some(Json::Array(rack)) = rack else { panic!("wanted the first track's rack") };
    rack.insert(rack.len(), row);
    Json::Object(fields)
}

fn old_band(clamp: bool) -> String {
    format!(r#"{{"kind":"motion","bandCount":1,"bands":[{{"mode":"phaser","phaser":{{"stageClamp":{clamp},"sweepFloorHz":5,"depthOctaves":24,"rateHz":0.5,"stages":2,"spread":0,"feedback":0,"blend":1}}}}]}}"#)
}

#[test]
fn a_new_phaser_row_is_one_band_on_at_full_wet_at_every_default() {
    let slot = Slot::new(Kind::Phaser);
    let bands = phaser_of(&slot);
    assert_eq!((slot.wet, slot.bypass, bands.count()), (1.0, false, 1), "wanted a new Phaser row at full wet, not bypassed, on one band");
    let band = bands.bands[0];
    assert_eq!((band.on, band.solo, band.mute, band.input_db, band.output_db, band.wet), (true, false, false, 0.0, 0.0, 1.0), "wanted the new row's band on, unsoloed, unmuted, at unity and full wet");
    let wanted = PhaserStage {
        routing: Routing::Single,
        stages: 4,
        rate_ratio: 1.618_033_988_7,
        stage_offset: 0,
        sync: false,
        division: Division::Quarter,
        rate_hz: 0.5,
        depth_octaves: 2.0,
        center_hz: 800.0,
        stage_clamp: false,
        sweep_floor_hz: 20.0,
        sweep_ceiling_hz: 18_000.0,
        spread: 0.5,
        stage_spread: 0.0,
        start_phase: 0.0,
        feedback: 0.3,
        feedback_low_cut_hz: 120.0,
        feedback_high_cut_hz: 8000.0,
        blend: 0.5,
    };
    assert_eq!(band.stage, wanted, "wanted the new band's phaser at the documented defaults");
    assert_eq!(slot.to_json(), bare(), "wanted a new Phaser row saved as its kind alone, got {}", slot.to_json().write());
}

#[test]
fn the_manual_gives_every_kept_phaser_key_its_range_and_default() {
    let manual = manual();
    let band = band_manual(&manual);
    assert_eq!(keys(band), ["on", "solo", "mute", "inputDb", "outputDb", "wet", "phaser"], "wanted a phaser band's keys");
    let stage = band.get("phaser").expect("wanted the band's phaser keys");
    let divisions = format!("one of {}; default 1/4", LABELS.join(", "));
    let wanted: [(&str, &str); 19] = [
        ("routing", "one of single, series; default single"),
        ("stages", "one of 2, 4, 6, 8, 12, 16; default 4"),
        ("rateRatio", "number 0.25 to 4, default 1.6180339887"),
        ("stageOffset", "whole number -4 to 4, default 0"),
        ("sync", "true or false, default false"),
        ("division", &divisions),
        ("rateHz", "number 0.01 to 400, default 0.5"),
        ("depthOctaves", "number 0 to 24, default 2"),
        ("centerHz", "number 30 to 8000, default 800"),
        ("stageClamp", "true or false, default false"),
        ("sweepFloorHz", "number 1 to 20, default 20"),
        ("sweepCeilingHz", "number 1000 to 20000, default 18000"),
        ("spread", "number 0 to 1, default 0.5"),
        ("stageSpreadOctaves", "number 0 to 4, default 0"),
        ("startPhase", "number 0 to 1, default 0"),
        ("feedback", "number -1 to 1, default 0.3"),
        ("feedbackLowCutHz", "number 20 to 1000, default 120"),
        ("feedbackHighCutHz", "number 1000 to 20000, default 8000"),
        ("blend", "number 0 to 1, default 0.5"),
    ];
    assert_eq!(keys(stage), wanted.map(|(key, _)| key), "wanted exactly the kept phaser keys in the manual");
    for (key, range) in wanted {
        let line = stage.get(key).and_then(Json::as_str).unwrap_or_else(|| panic!("wanted {key} in the manual"));
        assert_eq!(line.split(": ").next(), Some(range), "wanted {key} listed as {range}, got {line}");
    }
    for (key, about) in [("sweepFloorHz", "lowest stage frequency"), ("sweepCeilingHz", "highest stage frequency")] {
        let line = stage.get(key).and_then(Json::as_str).unwrap_or_default();
        assert!(line.ends_with(about), "wanted {key} described as the {about}, got {line}");
    }
}

#[test]
fn the_removed_phaser_controls_are_gone_from_the_manual_the_knobs_and_the_face() {
    let manual = manual();
    let stage = band_manual(&manual).get("phaser").expect("wanted the band's phaser keys");
    let routing = stage.get("routing").and_then(Json::as_str).unwrap_or_default();
    assert!(!routing.contains("parallel"), "wanted ROUTING without Parallel, got {routing}");
    for key in GONE_KEYS {
        assert!(stage.get(key).is_none(), "wanted {key} gone from the phaser's manual, got {}", stage.write());
        let knobbed: Vec<&str> = Kind::Phaser.knobs().iter().map(|knob| knob.path.as_str()).filter(|path| path.rsplit('/').next() == Some(key)).collect();
        assert!(knobbed.is_empty(), "wanted no Phaser knob saved under {key}, got {knobbed:?}");
    }
    let mut slot = Slot::new(Kind::Phaser);
    for band in BAND_NAMES {
        for name in GONE_CONTROLS {
            assert!(!phaser::PARAMS.iter().any(|param| (param.band, param.name) == (band, name)), "wanted {band} {name} gone from the phaser's params");
            assert!(!Kind::Phaser.knobs().iter().any(|knob| (knob.band, knob.name) == (band, name)), "wanted {band} {name} gone from the phaser's knobs");
            assert!(slot.automatable_of(band, name).is_none(), "wanted no {band} {name} on the face to arm");
            assert!(!slot.params.automatable(band, name), "wanted {band} {name} refused as a lane target");
            assert!(slot.assign(band, name, 1.0).is_none(), "wanted no {band} {name} on the face to set");
        }
    }
}

#[test]
fn a_saved_phaser_with_the_removed_keys_opens_and_plays_as_the_default_and_saves_without_them() {
    let old = opened(r#"{"kind":"phaser","bands":[{"phaser":{"routing":"parallel","shape":"square","rightOffsetOctaves":2,"vintage":true,"driveTimes":3,"width":0.4,"dry":0.6}}]}"#);
    assert_eq!(phaser_of(&old).bands[0].stage, PhaserStage::DEFAULT, "wanted a row saved with Parallel and the removed keys to open as the default phaser");
    assert_eq!(old.to_json(), bare(), "wanted the opened row saved without the removed keys, got {}", old.to_json().write());
    let input = noise(NOISE_SECONDS);
    let (now, plain) = (played(&old, &input), played(&Slot::new(Kind::Phaser), &input));
    assert!(now == plain, "wanted the old row to play bit for bit as a new Phaser row, worst delta {}", worst_delta(&now[0], &plain[0]).max(worst_delta(&now[1], &plain[1])));
}

#[test]
fn each_band_is_one_view_of_thirty_cells_grouped_as_the_face_says() {
    let slot = Slot::new(Kind::Phaser);
    assert_eq!(slot.views(), 1, "wanted the Phaser row to keep one view per band");
    let pickable = (0..CELLS_PER_BAND * BANDS + 8).filter(|cell| slot.setting_of(*cell).is_some()).count();
    assert!(slot.setting_of(CELLS_PER_BAND * BANDS - 1).is_some() && slot.setting_of(CELLS_PER_BAND * BANDS).is_none(), "wanted {} cells across {BANDS} bands, the last one band 4's CLAMP", CELLS_PER_BAND * BANDS);
    let first: Vec<(&str, &str)> = (0..CELLS_PER_BAND).filter_map(|cell| slot.setting_of(cell)).map(|(band, name, _)| (band, name)).collect();
    let wanted = [
        ("PHASER 1", "ROUTING"),
        ("BANDS", "SLOPE"),
        ("PHASER 1", "DIVISION"),
        ("PHASER 1", "RATE"),
        ("PHASER 1", "SYNC"),
        ("PHASER 1", "PHASE"),
        ("PHASER 1", "SPREAD"),
        ("PHASER 1", "CENTER"),
        ("PHASER 1", "DEPTH"),
        ("PHASER 1", "SWEEP FLOOR"),
        ("PHASER 1", "SWEEP CEILING"),
        ("PHASER 1", "FEEDBACK"),
        ("PHASER 1", "FEEDBACK LOW CUT"),
        ("PHASER 1", "FEEDBACK HIGH CUT"),
        ("PHASER 1", "RATE RATIO"),
        ("PHASER 1", "STAGE OFFSET"),
        ("PHASER 1", "BLEND"),
        ("BAND 1", "WET"),
        ("PHASER 1", "STAGES"),
        ("PHASER 1", "STAGE SPREAD"),
        ("PHASER 1", "STAGE CLAMP"),
    ];
    assert_eq!(first, wanted, "wanted band 1's view to hold its 21 controls among 9 titles");
    assert_eq!(pickable, wanted.len() * BANDS, "wanted {} controls across the four band views", wanted.len() * BANDS);
    for (group, names) in [("SWEEP", &["CENTER", "DEPTH", "SWEEP FLOOR", "SWEEP CEILING"][..]), ("FEEDBACK", &["FEEDBACK", "FEEDBACK LOW CUT", "FEEDBACK HIGH CUT"][..])] {
        let rects: Vec<_> = names.iter().map(|name| slot.automated_rect("PHASER 1", name, VIEW_ONE).unwrap_or_else(|| panic!("wanted PHASER 1 {name} on band 1's view"))).collect();
        assert!(rects.windows(2).all(|pair| pair[0].y == pair[1].y && pair[0].x < pair[1].x), "wanted {group} to hold {names:?} side by side on one row, got {rects:?}");
    }
}

#[test]
fn the_default_floor_and_ceiling_are_the_old_fixed_20_hz_and_18_khz_with_clamp_off_and_on() {
    for clamp in [false, true] {
        let limits = limits_at(deep(PhaserStage { stage_clamp: clamp, ..PhaserStage::DEFAULT }), SAMPLE_RATE);
        assert_limits(&limits, 20.0, 18_000.0, &format!("defaults, CLAMP {clamp}"));
    }
}

#[test]
fn a_deep_sweep_stays_between_floor_and_ceiling_wherever_they_are_set() {
    for clamp in [false, true] {
        for (floor, ceiling) in [(5.0, 4000.0), (1.0, 1000.0), (20.0, 20_000.0), (12.0, 9000.0)] {
            let stage = deep(PhaserStage { stage_clamp: clamp, sweep_floor_hz: floor, sweep_ceiling_hz: ceiling, ..PhaserStage::DEFAULT });
            assert_limits(&limits_at(stage, SAMPLE_RATE), floor, ceiling, &format!("FLOOR {floor} Hz, CEILING {ceiling} Hz, CLAMP {clamp}"));
        }
    }
}

#[test]
fn the_ceiling_stays_a_kilohertz_under_half_the_sample_rate() {
    let held = LOW_RATE / 2.0 - 1000.0;
    for ceiling in [PhaserStage::CEILING_HZ, PhaserStage::MAX_CEILING_HZ, held + 500.0] {
        let limits = limits_at(deep(PhaserStage { sweep_ceiling_hz: ceiling, ..PhaserStage::DEFAULT }), LOW_RATE);
        assert!((limits.highest / held - 1.0).abs() < LIMIT_SHARE, "at {LOW_RATE} Hz wanted CEILING {ceiling} Hz held at {held} Hz, a kilohertz under half the rate, the sweep reached {:.1} Hz", limits.highest);
    }
    let under = limits_at(deep(PhaserStage { sweep_ceiling_hz: held - 3000.0, ..PhaserStage::DEFAULT }), LOW_RATE);
    assert!((under.highest / (held - 3000.0) - 1.0).abs() < LIMIT_SHARE, "at {LOW_RATE} Hz wanted a CEILING under the guard kept as set, at {} Hz, the sweep reached {:.1} Hz", held - 3000.0, under.highest);
}

#[test]
fn with_clamp_off_spaced_stages_keep_their_spacing_at_the_limits_and_with_clamp_on_they_meet_there() {
    let spacing = 2.0;
    let rate = SAMPLE_RATE;
    let (floor, ceiling) = (PhaserStage::MAX_FLOOR_HZ, PhaserStage::CEILING_HZ);
    let half = |octave: f64| (spacing * octave).exp2();
    let wanted = [
        (false, phase_through(HIGH_PROBE_HZ, &[ceiling * half(-0.5), ceiling], rate), phase_through(LOW_PROBE_HZ, &[floor, floor * half(0.5)], rate)),
        (true, phase_through(HIGH_PROBE_HZ, &[ceiling, ceiling], rate), phase_through(LOW_PROBE_HZ, &[floor, floor], rate)),
    ];
    for (clamp, top, bottom) in wanted {
        let limits = limits_at(deep(PhaserStage { stage_clamp: clamp, stage_spread: spacing, ..PhaserStage::DEFAULT }), rate);
        assert!((limits.top_lag - top).abs() < LAG_RADIANS, "CLAMP {clamp}, SPACING {spacing} octaves: wanted the two stages at the sweep's top to turn a {HIGH_PROBE_HZ} Hz probe {top:.4} rad, got {:.4} rad", limits.top_lag);
        assert!((limits.bottom_lag - bottom).abs() < LAG_RADIANS, "CLAMP {clamp}, SPACING {spacing} octaves: wanted the two stages at the sweep's bottom to turn a {LOW_PROBE_HZ} Hz probe {bottom:.4} rad, got {:.4} rad", limits.bottom_lag);
    }
}

#[test]
fn each_pair_of_stages_adds_a_notch_where_the_stacked_phase_turns_half_a_cycle() {
    for stages in phaser::STAGES {
        let found = notches(&response(&one_stage(held(800.0, stages))));
        assert_notches_at(&found, &stacked(800.0, stages), &format!("{stages} stages at 800 Hz"));
    }
}

#[test]
fn center_carries_every_notch_with_it() {
    for center in [100.0, 400.0, 3200.0] {
        let found = notches(&response(&one_stage(held(center, 4))));
        assert_notches_at(&found, &stacked(center, 4), &format!("4 stages at {center} Hz"));
    }
}

#[test]
fn spacing_spreads_the_stages_and_pushes_the_notches_apart() {
    let plain = stacked(800.0, 4);
    for octaves in [1.0, 2.0] {
        let wanted = spread_notches(800.0, 4, octaves);
        assert!(wanted[0] < plain[0] && wanted[1] > plain[1], "wanted the model's spread notches {wanted:.1?} outside the stacked {plain:.1?}");
        let found = notches(&response(&one_stage(PhaserStage { stage_spread: octaves, ..held(800.0, 4) })));
        assert_notches_at(&found, &wanted, &format!("4 stages at 800 Hz spread {octaves} octaves"));
    }
}

#[test]
fn blend_sets_the_notch_depth_from_none_to_full_at_half_and_back() {
    let notch = stacked(800.0, 4)[1];
    for (blend, wanted) in [(0.0, 0.0), (0.25, HALF_DEPTH_DB), (0.5, f64::NEG_INFINITY), (0.75, HALF_DEPTH_DB), (1.0, 0.0)] {
        let ir = response(&one_stage(PhaserStage { blend, ..held(800.0, 4) }));
        let at = gain_db(&ir, notch);
        if wanted.is_finite() {
            assert!((at - wanted).abs() < FLAT_DB, "BLEND {blend}: wanted {wanted:.2} dB at the stacked notch {notch:.1} Hz, got {at:.3} dB");
        } else {
            assert!(at < DEEP_DB, "BLEND {blend}: wanted the notch at {notch:.1} Hz deeper than {DEEP_DB} dB, got {at:.1} dB");
        }
        if blend == 0.0 || blend == 1.0 {
            let scanned = scan(&ir);
            let worst = scanned.iter().map(|(_, db)| db.abs()).fold(0.0, f64::max);
            assert!(worst < FLAT_DB, "BLEND {blend}: wanted a flat response from {LOW_HZ} to {HIGH_HZ} Hz within {FLAT_DB} dB, got {worst:.4} dB off");
        }
    }
}

#[test]
fn row_wet_crossfades_the_phased_signal_so_half_wet_halves_the_notch() {
    let notch = stacked(800.0, 4)[1];
    let ir = response(&Slot { wet: 0.5, ..one_stage(held(800.0, 4)) });
    let at = gain_db(&ir, notch);
    assert!((at - HALF_DEPTH_DB).abs() < FLAT_DB, "wanted a half wet row to leave the notch at {notch:.1} Hz at {HALF_DEPTH_DB:.2} dB, three quarters dry against a quarter swept, got {at:.3} dB");
}

#[test]
fn wet_zero_on_the_row_or_the_band_passes_the_input_bit_for_bit() {
    let input = noise(NOISE_SECONDS);
    let rows = [("row WET 0", Slot { wet: 0.0, ..Slot::new(Kind::Phaser) }), ("band WET 0", one_band(Band::<PhaserStage> { wet: 0.0, ..Band::DEFAULT }))];
    for (what, slot) in rows {
        let out = played(&slot, &input);
        assert!(out == input, "{what}: wanted the input passed bit for bit, worst delta {}", worst_delta(&out[0], &input[0]).max(worst_delta(&out[1], &input[1])));
    }
}

#[test]
fn positive_feedback_lifts_a_peak_between_the_notches_that_grows_with_the_amount() {
    let [low, high] = [stacked(800.0, 4)[0], stacked(800.0, 4)[1]];
    let mut lifts = Vec::new();
    for feedback in [0.0, 0.3, 0.6, 0.9] {
        let ir = response(&one_stage(PhaserStage { feedback, feedback_low_cut_hz: PhaserStage::MIN_LOW_CUT_HZ, feedback_high_cut_hz: PhaserStage::HIGH_CUT_OFF_HZ, ..held(800.0, 4) }));
        lifts.push((feedback, loudest(&ir, low, high)));
    }
    assert!(lifts[0].1.1.abs() < FLAT_DB, "wanted no lift above unity between the notches without feedback, got {:.3} dB", lifts[0].1.1);
    assert!(lifts.windows(2).all(|pair| pair[1].1.1 > pair[0].1.1 + 1.0), "wanted each step of feedback to lift the peak between {low:.0} and {high:.0} Hz by more than 1 dB, got {lifts:.2?}");
    assert!(lifts[3].1.1 > 12.0, "wanted feedback 90% to lift a resonant peak over +12 dB, got {:.2} dB at {:.0} Hz", lifts[3].1.1, lifts[3].1.0);
}

#[test]
fn negative_feedback_lifts_the_notches_into_peaks() {
    let plain = stacked(800.0, 4);
    let open = PhaserStage { feedback_low_cut_hz: PhaserStage::MIN_LOW_CUT_HZ, feedback_high_cut_hz: PhaserStage::HIGH_CUT_OFF_HZ, ..held(800.0, 4) };
    let ir = response(&one_stage(PhaserStage { feedback: -0.7, ..open }));
    for notch in &plain {
        let at = gain_db(&ir, *notch);
        assert!(at > 3.0, "wanted feedback -70% to turn the notch at {notch:.1} Hz into a peak over +3 dB, got {at:.2} dB");
    }
    let lifted = notches(&ir).into_iter().filter(|(hz, _)| plain.iter().any(|notch| (hz / notch - 1.0).abs() < 0.1)).count();
    assert_eq!(lifted, 0, "wanted no notch left within 10% of {plain:.1?} Hz under negative feedback");
}

#[test]
fn the_low_cut_thins_the_feedbacks_low_peak_and_the_high_cut_darkens_its_high_one() {
    let lift = |center: f64, low_cut: f64, high_cut: f64| {
        let ir = response(&one_stage(PhaserStage { feedback: 0.7, feedback_low_cut_hz: low_cut, feedback_high_cut_hz: high_cut, ..held(center, 4) }));
        loudest(&ir, center / 4.0, (center * 4.0).min(HIGH_HZ)).1
    };
    let open_high = PhaserStage::HIGH_CUT_OFF_HZ;
    let (low_open, low_cut) = (lift(150.0, PhaserStage::MIN_LOW_CUT_HZ, open_high), lift(150.0, PhaserStage::MAX_LOW_CUT_HZ, open_high));
    assert!(low_open - low_cut > 6.0, "wanted LOW CUT at 1000 Hz to take more than 6 dB off the feedback's peak near 150 Hz, got {low_open:.2} dB open and {low_cut:.2} dB cut");
    let (high_open, high_cut) = (lift(6000.0, PhaserStage::MIN_LOW_CUT_HZ, open_high), lift(6000.0, PhaserStage::MIN_LOW_CUT_HZ, PhaserStage::MIN_HIGH_CUT_HZ));
    assert!(high_open - high_cut > 6.0, "wanted HIGH CUT at 1000 Hz to take more than 6 dB off the feedback's peak near 6 kHz, got {high_open:.2} dB open and {high_cut:.2} dB cut");
    let (default_low, default_high) = (lift(150.0, 120.0, 8000.0), lift(6000.0, 120.0, 8000.0));
    assert!(default_low < low_open && default_high < high_open, "wanted the default cuts, 120 Hz and 8 kHz, to sit between open and shut, got {default_low:.2} dB against {low_open:.2} open near 150 Hz and {default_high:.2} dB against {high_open:.2} open near 6 kHz");
}

#[test]
fn series_runs_a_second_phaser_whose_stages_add_their_notches() {
    for (offset, total) in [(-2, 6), (0, 8), (4, 12)] {
        let found = notches(&response(&one_stage(PhaserStage { routing: Routing::Series, stage_offset: offset, ..held(800.0, 4) })));
        assert_notches_at(&found, &stacked(800.0, total), &format!("Series, 4 stages and STAGE OFFSET {offset}"));
    }
    let single = notches(&response(&one_stage(PhaserStage { stage_offset: 4, ..held(800.0, 4) })));
    assert_notches_at(&single, &stacked(800.0, 4), "Single, 4 stages and STAGE OFFSET 4");
}

#[test]
fn rate_ratio_runs_the_second_phasers_sweep_at_its_multiple_of_the_rate() {
    let rate_hz = 0.5;
    for ratio in [0.25, 2.0, 3.0] {
        let stage = PhaserStage { routing: Routing::Series, rate_ratio: ratio, rate_hz, depth_octaves: 2.0, spread: 0.0, ..tracker(PhaserStage::DEFAULT) };
        let out = played(&one_stage(stage), &tones(&[PROBE_HZ], 4.0, SAMPLE_RATE, PROBE_LEVEL));
        let measured = lags(&out[0], PROBE_HZ, SAMPLE_RATE, PROBE_WINDOW);
        let lag_of = |ratio: f64, at: f64| phase_through(PROBE_HZ, &[modelled(&stage, rate_hz, 0.0, at); 2], SAMPLE_RATE) + phase_through(PROBE_HZ, &[modelled(&stage, rate_hz * ratio, 0.0, at); 2], SAMPLE_RATE);
        let apart = |a: f64, b: f64| (a - b + PI).rem_euclid(TAU) - PI;
        let worst = measured.iter().map(|&(at, lag)| (apart(lag, lag_of(ratio, at)).abs(), at)).fold((0.0, 0.0), |worst, at| if at.0 > worst.0 { at } else { worst });
        let unlike = measured.iter().map(|&(at, lag)| apart(lag, lag_of(1.0, at)).abs()).fold(0.0, f64::max);
        assert!(worst.0 < LAG_RADIANS * 2.5, "RATE RATIO {ratio}: wanted the two phasers' lag on a {PROBE_HZ} Hz probe to follow sweeps at {rate_hz} and {} Hz within {} rad, it strayed {:.4} rad at {:.3} s", rate_hz * ratio, LAG_RADIANS * 2.5, worst.0, worst.1);
        assert!(unlike > 0.5, "RATE RATIO {ratio}: wanted the render told apart from two sweeps in step, got at most {unlike:.4} rad apart");
    }
}

#[test]
fn the_second_phaser_cells_are_offered_only_in_series_where_they_move_the_sound() {
    let input = noise(NOISE_SECONDS);
    for routing in [Routing::Single, Routing::Series] {
        let base = one_stage(PhaserStage { routing, ..PhaserStage::DEFAULT });
        let plain = played(&base, &input);
        for (name, moved) in [("RATE RATIO", PhaserStage { routing, rate_ratio: 3.0, ..PhaserStage::DEFAULT }), ("STAGE OFFSET", PhaserStage { routing, stage_offset: 4, ..PhaserStage::DEFAULT })] {
            let delta = worst_delta(&played(&one_stage(moved), &input)[0], &plain[0]);
            let series = routing == Routing::Series;
            assert_eq!(offered(&base, "PHASER 1", name), series, "wanted {name} offered {} in {routing:?}", if series { "" } else { "not" });
            if series {
                assert!(delta > MOVED_DELTA, "wanted {name} to move the Series sound, worst delta {delta}");
            } else {
                assert!(delta < SILENT_DELTA, "wanted {name} to leave the Single sound alone, worst delta {delta}");
            }
        }
    }
}

#[test]
fn clamp_is_offered_only_with_spacing_where_it_moves_the_sound() {
    let input = noise(NOISE_SECONDS);
    for spacing in [0.0, 2.0] {
        let base = one_stage(deep(PhaserStage { stage_spread: spacing, ..PhaserStage::DEFAULT }));
        let clamped = one_stage(deep(PhaserStage { stage_spread: spacing, stage_clamp: true, ..PhaserStage::DEFAULT }));
        let delta = worst_delta(&played(&clamped, &input)[0], &played(&base, &input)[0]);
        let spaced = spacing > 0.0;
        assert_eq!(offered(&base, "PHASER 1", "STAGE CLAMP"), spaced, "wanted CLAMP offered {spaced} at SPACING {spacing} octaves");
        if spaced {
            assert!(delta > MOVED_DELTA, "wanted CLAMP to move the sound at SPACING {spacing} octaves, worst delta {delta}");
        } else {
            assert!(delta < SILENT_DELTA, "wanted CLAMP to leave the sound alone at SPACING 0, worst delta {delta}");
        }
    }
}

#[test]
fn changing_stages_or_routing_mid_play_glides_over_ten_milliseconds_without_a_click() {
    let at = (0.25 * SAMPLE_RATE) as usize / BLOCK * BLOCK;
    let fade = (0.01 * SAMPLE_RATE) as usize;
    let input = tones(&[1000.0], 0.5, SAMPLE_RATE, TONE_LEVEL);
    let step = |samples: &[f32]| samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0f32, f32::max);
    for (what, after) in [("STAGES 4 to 8", held(800.0, 8)), ("STAGES 4 to 16", held(800.0, 16)), ("ROUTING Single to Series", PhaserStage { routing: Routing::Series, ..held(800.0, 4) })] {
        let (before, after) = (one_stage(held(800.0, 4)), one_stage(after));
        let mut effect = Effect::new(Kind::Phaser, SAMPLE_RATE, BLOCK);
        let [mut left, mut right] = input.clone();
        let mut done = 0;
        while done < left.len() {
            let n = BLOCK.min(left.len() - done);
            let slot = if done < at { &before } else { &after };
            effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock(SAMPLE_RATE, BPM, 0.0, done));
            done += n;
        }
        let fresh = played(&after, &input);
        let steady = step(&left[at - 4 * fade..at]).max(step(&fresh[0][at..at + 4 * fade]));
        let crossing = step(&left[at - 1..at + 2 * fade]);
        assert!(crossing <= 1.05 * steady, "{what} at {:.3} s: wanted the change to glide, no sample step past {:.4}, the steady tone's largest, got {crossing:.4}", at as f64 / SAMPLE_RATE, 1.05 * steady);
        let settled = at + 10 * fade;
        let delta = worst_delta(&left[settled..], &fresh[0][settled..]);
        assert!(delta < 1e-4, "{what}: wanted the row settled into the new setting {} ms after the change, worst delta {delta} against the row played that way throughout", 10 * fade * 1000 / SAMPLE_RATE as usize);
    }
}

#[test]
fn the_sweep_is_a_sine_of_depth_octaves_around_center_at_rate_from_phase() {
    for (center_hz, depth_octaves, rate_hz, start_phase) in [(800.0, 2.0, 0.5, 0.0), (1000.0, 1.0, 1.0, 0.25), (600.0, 3.0, 0.25, 0.6), (800.0, 0.0, 0.5, 0.0)] {
        let stage = PhaserStage { center_hz, depth_octaves, rate_hz, start_phase, ..PhaserStage::DEFAULT };
        let [left, _] = tracked(stage, 4.0);
        assert_follows(&left, &stage, rate_hz, start_phase, &format!("CENTER {center_hz} Hz, DEPTH {depth_octaves}, RATE {rate_hz} Hz, PHASE {start_phase}"));
    }
}

#[test]
fn rate_sets_how_many_sweeps_a_second() {
    for rate_hz in [0.5, 1.0, 2.5, 6.0] {
        let [left, _] = tracked(PhaserStage { rate_hz, ..PhaserStage::DEFAULT }, 3.0 / rate_hz + 2.0 * SKIP_SECONDS);
        let measured = period(&left, PhaserStage::DEFAULT.center_hz);
        assert!((measured * rate_hz - 1.0).abs() < PERIOD_SHARE, "RATE {rate_hz} Hz: wanted a sweep every {:.4} s, got one every {measured:.4} s", 1.0 / rate_hz);
    }
}

#[test]
fn sync_runs_the_sweep_at_the_tempo_division_whatever_the_rate() {
    for (bpm, division, hz) in [(BPM, Division::Quarter, 2.0), (SLOW_BPM, Division::Quarter, 1.5), (BPM, Division::Half, 1.0), (BPM, Division::Eighth, 4.0)] {
        let stage = PhaserStage { sync: true, division, rate_hz: 0.1, ..PhaserStage::DEFAULT };
        let [left, _] = tracked_at(stage, 3.0 / hz + 2.0 * SKIP_SECONDS, bpm, 0.0);
        let measured = period(&left, stage.center_hz);
        assert!((measured * hz - 1.0).abs() < PERIOD_SHARE, "SYNC {} at {bpm} BPM: wanted a sweep every {:.4} s, got one every {measured:.4} s", division.name(), 1.0 / hz);
    }
    let unsynced = PhaserStage { rate_hz: 0.5, ..PhaserStage::DEFAULT };
    let [left, _] = tracked_at(unsynced, 6.5, SLOW_BPM, 0.0);
    let measured = period(&left, unsynced.center_hz);
    assert!((measured * 0.5 - 1.0).abs() < PERIOD_SHARE, "wanted an unsynced sweep at RATE 0.5 Hz to keep its rate at {SLOW_BPM} BPM, got one sweep every {measured:.4} s");
}

#[test]
fn a_sweep_started_mid_song_stands_where_the_song_position_puts_it() {
    let anchor = 4.5;
    let synced = PhaserStage { sync: true, division: Division::Quarter, start_phase: 0.1, ..PhaserStage::DEFAULT };
    let [left, _] = tracked_at(synced, 2.0, BPM, anchor);
    assert_follows(&left, &synced, 2.0, 0.1 + anchor, &format!("SYNC 1/4 started at beat {anchor}"));
    let free = PhaserStage { rate_hz: 0.5, start_phase: 0.1, ..PhaserStage::DEFAULT };
    let [left, _] = tracked_at(free, 2.0, BPM, anchor);
    let seconds = anchor * 60.0 / BPM;
    assert_follows(&left, &free, 0.5, 0.1 + 0.5 * seconds, &format!("RATE 0.5 Hz started at beat {anchor}, {seconds} s in"));
}

#[test]
fn phase_sets_where_the_sweep_starts() {
    let stage = PhaserStage { rate_hz: 0.25, depth_octaves: 2.0, ..PhaserStage::DEFAULT };
    for (start_phase, octave) in [(0.0, 0.0), (0.25, 1.0), (0.5, 0.0), (0.75, -1.0)] {
        let [left, _] = tracked(PhaserStage { start_phase, ..stage }, 0.5);
        let (at, hz) = left[0];
        let wanted = modelled(&stage, stage.rate_hz, start_phase, at);
        assert!((hz / wanted).log2().abs() < TRACK_OCTAVES, "PHASE {start_phase}: wanted the sweep at {at:.3} s at {wanted:.1} Hz, {octave} octave from CENTER at the start, got {hz:.1} Hz");
    }
}

#[test]
fn spread_sets_the_right_sweep_behind_the_left_by_up_to_half_a_turn() {
    let input = tones(&[PROBE_HZ], 1.0, SAMPLE_RATE, PROBE_LEVEL);
    let same = played(&one_stage(PhaserStage { spread: 0.0, ..PhaserStage::DEFAULT }), &input);
    let delta = worst_delta(&same[0], &same[1]);
    assert!(delta < SILENT_DELTA, "wanted SPREAD 0 to keep both sides alike on a mono input, worst delta {delta}");
    for spread in [0.5, 1.0] {
        let stage = PhaserStage { spread, depth_octaves: 2.0, rate_hz: 0.5, ..PhaserStage::DEFAULT };
        let [left, right] = tracked(stage, 3.0);
        assert_follows(&left, &stage, 0.5, 0.0, &format!("SPREAD {spread}, left"));
        assert_follows(&right, &stage, 0.5, 0.5 * spread, &format!("SPREAD {spread}, right"));
    }
}

#[test]
fn a_muted_band_silences_its_range_and_a_soloed_band_is_heard_alone() {
    let (low, high) = reference_tones();
    for (what, slot, low_gone) in [
        ("band 1 MUTE", split(SPLIT_HZ, [Band { mute: true, ..passing() }, passing()]), true),
        ("band 2 MUTE", split(SPLIT_HZ, [passing(), Band { mute: true, ..passing() }]), false),
        ("band 2 SOLO", split(SPLIT_HZ, [passing(), Band { solo: true, ..passing() }]), true),
        ("band 1 SOLO", split(SPLIT_HZ, [Band { solo: true, ..passing() }, passing()]), false),
    ] {
        let (got_low, got_high) = heard_tones(&slot);
        let (gone, kept, gone_hz, kept_hz) = if low_gone { (low - got_low, got_high - high, LOW_TONE_HZ, HIGH_TONE_HZ) } else { (high - got_high, got_low - low, HIGH_TONE_HZ, LOW_TONE_HZ) };
        assert!(gone > GONE_DB, "{what}: wanted the {gone_hz} Hz tone more than {GONE_DB} dB down, got {gone:.1} dB");
        assert!(kept.abs() < KEPT_DB, "{what}: wanted the {kept_hz} Hz tone kept within {KEPT_DB} dB, got {kept:.3} dB");
    }
}

#[test]
fn a_band_turned_off_passes_its_range_while_the_band_on_phases_its_own() {
    let (low, high) = reference_tones();
    let both = heard_tones(&split(SPLIT_HZ, [notching(LOW_TONE_HZ), notching(HIGH_TONE_HZ)]));
    assert!(low - both.0 > NOTCHED_DB && high - both.1 > NOTCHED_DB, "wanted both bands' notches on their tones, more than {NOTCHED_DB} dB down, got {:.1} and {:.1} dB", low - both.0, high - both.1);
    let low_off = heard_tones(&split(SPLIT_HZ, [Band { on: false, ..notching(LOW_TONE_HZ) }, notching(HIGH_TONE_HZ)]));
    assert!((low_off.0 - low).abs() < KEPT_DB && high - low_off.1 > NOTCHED_DB, "band 1 off: wanted {LOW_TONE_HZ} Hz passed within {KEPT_DB} dB and {HIGH_TONE_HZ} Hz notched, got {:.3} and {:.1} dB", low_off.0 - low, high - low_off.1);
    let high_off = heard_tones(&split(SPLIT_HZ, [notching(LOW_TONE_HZ), Band { on: false, ..notching(HIGH_TONE_HZ) }]));
    assert!((high_off.1 - high).abs() < KEPT_DB && low - high_off.0 > NOTCHED_DB, "band 2 off: wanted {HIGH_TONE_HZ} Hz passed within {KEPT_DB} dB and {LOW_TONE_HZ} Hz notched, got {:.3} and {:.1} dB", high_off.1 - high, low - high_off.0);
}

#[test]
fn moving_the_crossover_moves_which_band_a_tone_lands_in() {
    let muted_low = |crossovers: [f64; 3]| {
        let out = played(&split(crossovers, [Band { mute: true, ..passing() }, passing()]), &tones(&[MIDDLE_TONE_HZ], TONE_SECONDS, SAMPLE_RATE, TONE_LEVEL));
        level_db(&out, MIDDLE_TONE_HZ)
    };
    let reference = level_db(&played(&split(LOW_SPLIT_HZ, [off(), off()]), &tones(&[MIDDLE_TONE_HZ], TONE_SECONDS, SAMPLE_RATE, TONE_LEVEL)), MIDDLE_TONE_HZ);
    let (above, below) = (muted_low(LOW_SPLIT_HZ), muted_low(HIGH_SPLIT_HZ));
    assert!((above - reference).abs() < KEPT_DB, "wanted a {MIDDLE_TONE_HZ} Hz tone above a {} Hz crossover kept when band 1 is muted, got {:.3} dB", LOW_SPLIT_HZ[0], above - reference);
    assert!(reference - below > LEAKED_DB, "wanted a {MIDDLE_TONE_HZ} Hz tone below an {} Hz crossover silenced with band 1, more than {LEAKED_DB} dB down, got {:.1} dB", HIGH_SPLIT_HZ[0], reference - below);
}

#[test]
fn band_input_output_and_wet_act_on_their_own_band_alone() {
    let (low, high) = reference_tones();
    for (what, band) in [("OUTPUT", Band { output_db: BAND_TRIM_DB, ..passing() }), ("INPUT", Band { input_db: BAND_TRIM_DB, ..passing() })] {
        let (got_low, got_high) = heard_tones(&split(SPLIT_HZ, [band, passing()]));
        assert!((got_low - low - BAND_TRIM_DB).abs() < TRIM_TOLERANCE_DB, "band 1 {what} {BAND_TRIM_DB} dB: wanted {LOW_TONE_HZ} Hz down by it, got {:.3} dB", got_low - low);
        assert!((got_high - high).abs() < KEPT_DB, "band 1 {what} {BAND_TRIM_DB} dB: wanted {HIGH_TONE_HZ} Hz untouched, got {:.3} dB", got_high - high);
    }
    let half = heard_tones(&split(SPLIT_HZ, [Band { wet: 0.5, ..notching(LOW_TONE_HZ) }, passing()]));
    assert!((half.0 - low - HALF_DEPTH_DB).abs() < TRIM_TOLERANCE_DB, "band 1 WET 50%: wanted its notch on {LOW_TONE_HZ} Hz halved to {HALF_DEPTH_DB:.2} dB, got {:.3} dB", half.0 - low);
    let dry = heard_tones(&split(SPLIT_HZ, [Band { wet: 0.0, ..notching(LOW_TONE_HZ) }, passing()]));
    assert!((dry.0 - low).abs() < KEPT_DB, "band 1 WET 0: wanted {LOW_TONE_HZ} Hz passed within {KEPT_DB} dB, got {:.3} dB", dry.0 - low);
}

#[test]
fn the_soft_cap_bounds_the_summed_bands_between_18_and_24_dbfs() {
    let (knee, top) = (10f64.powf(CAP_KNEE_DB / 20.0), 10f64.powf(CAP_TOP_DB / 20.0));
    let capped = |x: f64| if x > knee { knee + (top - knee) * ((x - knee) / (top - knee)).tanh() } else { x };
    let input = tones(&[LOW_TONE_HZ], TONE_SECONDS, SAMPLE_RATE, 1.0);
    for (input_db, output_db) in [(0.0, BAND_TRIM_DB.abs()), (BAND_TRIM_DB.abs(), BAND_TRIM_DB.abs()), (24.0, 12.0)] {
        let band = Band { input_db, output_db, ..passing() };
        let out = played(&split(SPLIT_HZ, [band, band]), &input);
        let peak = f64::from(support::peak_of(&out[0][out[0].len() / 2..]));
        let pushed = 10f64.powf((input_db + output_db) / 20.0);
        let wanted = capped(pushed);
        assert!((peak - wanted).abs() < 0.02 * wanted, "INPUT +{input_db} and OUTPUT +{output_db} dB on both bands: wanted a full-scale tone pushed to {:.2} dBFS out of the row at {:.2} dBFS, the cap's knee +{CAP_KNEE_DB} and top +{CAP_TOP_DB} dBFS acting on the summed bands, got {:.2} dBFS", 20.0 * pushed.log10(), 20.0 * wanted.log10(), 20.0 * peak.log10());
        assert!(peak < top, "INPUT +{input_db} and OUTPUT +{output_db} dB on both bands: wanted the row under +{CAP_TOP_DB} dBFS, got {:.2} dBFS", 20.0 * peak.log10());
    }
}

#[test]
fn an_old_motion_phaser_band_with_clamp_off_opens_at_the_20_hz_floor_and_one_with_clamp_on_keeps_its_own() {
    for (clamp, floor) in [(false, PhaserStage::MAX_FLOOR_HZ), (true, 5.0)] {
        let rows = motion(&old_band(clamp));
        let stage = phaser_row(&rows).bands[0].stage;
        assert_eq!((stage.stage_clamp, stage.sweep_floor_hz), (clamp, floor), "wanted an old Motion phaser band saved with CLAMP {clamp} and FLOOR 5 Hz to open at FLOOR {floor} Hz");
        let Row::Effect(slot) = rows[0] else { panic!("wanted the old Motion row to open as an effect row") };
        let limits = limits_at(PhaserStage { ..phaser_of(&slot).bands[0].stage }, SAMPLE_RATE);
        assert!((limits.lowest / floor - 1.0).abs() < LIMIT_SHARE, "wanted the old CLAMP {clamp} band's sweep to bottom out at {floor} Hz, as it played before, got {:.2} Hz", limits.lowest);
    }
}

#[test]
fn an_old_motion_row_splits_so_the_phaser_row_keeps_the_split_with_the_other_kinds_bands_off() {
    let text = r#"{"kind":"motion","bandCount":3,"crossoversHz":[300,1200,6000],"crossoverSlope":"12","bands":[{"mode":"chorus"},{"mode":"phaser","wet":0.5,"phaser":{"centerHz":300,"stages":8}},{"mode":"phaser","solo":true,"phaser":{"routing":"series"}},{"mode":"flanger"}]}"#;
    let rows = motion(text);
    let kinds: Vec<Kind> = rows.iter().filter_map(|row| if let Row::Effect(slot) = row { Some(slot.kind()) } else { None }).collect();
    assert_eq!(kinds, [Kind::Chorus, Kind::Phaser], "wanted a Motion row of chorus and phaser bands, its fourth band beyond the count, split into a Chorus row then a Phaser row");
    let bands = phaser_row(&rows);
    assert_eq!((bands.band_count, bands.crossovers_hz, bands.slope), (3, [300.0, 1200.0, 6000.0], FreakSlope::TwoPole), "wanted the Phaser row to keep the band count, crossovers and slope");
    let ons: Vec<bool> = bands.bands.iter().map(|band| band.on).collect();
    assert_eq!(ons, [false, true, true, true], "wanted the chorus band off in the Phaser row and the phaser bands on");
    assert_eq!((bands.bands[1].wet, bands.bands[1].stage.center_hz, bands.bands[1].stage.stages), (0.5, 300.0, 8), "wanted band 2 to keep its wet, centre and stages");
    assert_eq!((bands.bands[2].solo, bands.bands[2].stage.routing), (true, Routing::Series), "wanted band 3 to keep its solo and Series routing");
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL)];
    let song = with_first_row(project.to_json(), json::parse(text).expect("wanted the Motion row to parse"));
    let opened = Project::from_json(&song).expect("wanted the song to open");
    let rack: Vec<Kind> = opened.tracks[0].rack.iter().filter_map(|row| if let Row::Effect(slot) = row { Some(slot.kind()) } else { None }).collect();
    assert_eq!(rack, [Kind::Chorus, Kind::Phaser], "wanted the song's Motion row, saved last in its rack, opened as its Chorus and Phaser rows, got {rack:?}");
    assert_eq!(phaser_row(&opened.tracks[0].rack), bands, "wanted the song's Phaser row as the row read alone");
}
