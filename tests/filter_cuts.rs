use bp::app::App;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{Face, Faced, H, Turn, View, W};
use bp::fx::params::{Filter, FlangerN, PhaserNStage, Slope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Picture, Readings, Slot};
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{DEFAULT_BPM, Project, Track};
use bp::spectrum::CURVE;
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};
use support::{BLOCK, SAMPLE_RATE, amplitude, call, effect, fixed_ids, one_stage};

const BPM: f64 = 120.0;
const OFF_LOW_HZ: f64 = 20.0;
const OFF_HIGH_HZ: f64 = 20_000.0;
const SLOPES: [(Slope, i32); 3] = [(Slope::Six, 1), (Slope::Twelve, 2), (Slope::TwentyFour, 4)];
const WETS: [f64; 3] = [0.25, 0.5, 1.0];
const LOW_CORNER_HZ: f64 = 1000.0;
const HIGH_CORNER_HZ: f64 = 2000.0;
const OCTAVES_PAST: [f64; 2] = [1.0, 2.0];
const SLOPE_WITHIN_DB: f64 = 0.1;
const TONE_SECONDS: f64 = 1.0;
const SETTLED_SECONDS: f64 = 0.5;
const SEED: u64 = 0xF17E_0000_0000_0003;
const CUT_KINDS: [Kind; 5] = [Kind::Filter, Kind::ChorusN, Kind::DelayN, Kind::FlangerN, Kind::ReverbN];
const CUTS: [(&str, &str, f64, f64); 2] = [("LOW CUT", "LOW CUT SLOPE", OFF_LOW_HZ, 500.0), ("HIGH CUT", "HIGH CUT SLOPE", OFF_HIGH_HZ, 5000.0)];
const STORED_STEEPNESS: f64 = 2.0;
const CELLS: usize = 64;
const VIEW: View = View { page: 0, tray: None };
const ROW: &str = "tracks/0/rack/1";
const UNHEARD: &str = "Kept, but not heard:";
const BASS_HZ: f64 = 40.0;
const BASS_LEVEL: f64 = 0.5;
const DRY_WITHIN_DB: f64 = 0.1;
const SWEEP_SECONDS: f64 = 3.0;
const WINDOW_SECONDS: f64 = 0.25;
const PHASER_CENTER_HZ: f64 = 60.0;

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug)]
enum Third {
    Left,
    Middle,
    Right,
}

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE).round() as usize
}

fn filter(filter: Filter) -> Slot {
    Slot { params: Params::Filter(filter), ..Slot::new(Kind::Filter) }
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut effect = Effect::new(slot.kind(), SAMPLE_RATE, BLOCK);
    let [mut left, mut right] = input.clone();
    let frames_per_beat = SAMPLE_RATE * 60.0 / BPM;
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    [left, right]
}

fn noise(seconds: f64) -> Vec<f32> {
    let mut state = SEED;
    (0..frames(seconds))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (0.5 * ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0)) as f32
        })
        .collect()
}

fn sine(hz: f64, level: f64, seconds: f64) -> Vec<f32> {
    (0..frames(seconds)).map(|frame| (level * (TAU * hz * frame as f64 / SAMPLE_RATE).sin()) as f32).collect()
}

fn warped(hz: f64) -> f64 {
    (PI * hz / SAMPLE_RATE).tan()
}

fn butterworth_db(hz: f64, corner_hz: f64, order: i32, low_cut: bool) -> f64 {
    let ratio = warped(hz) / warped(corner_hz);
    let gain = if low_cut { ratio.powi(order) } else { 1.0 } / (1.0 + ratio.powi(2 * order)).sqrt();
    20.0 * gain.log10()
}

fn level_db(slot: &Slot, hz: f64) -> f64 {
    let side = sine(hz, 0.5, TONE_SECONDS);
    let out = played(slot, &[side.clone(), side]);
    20.0 * (amplitude(&out[0][frames(SETTLED_SECONDS)..], hz) / 0.5).log10()
}

fn same(a: &Stereo, b: &Stereo) -> Option<(usize, usize)> {
    (0..2).find_map(|side| a[side].iter().zip(&b[side]).position(|(x, y)| x.to_bits() != y.to_bits()).map(|frame| (side, frame)))
}

fn cell_of(slot: &Slot, band: &str, name: &str) -> usize {
    (0..CELLS).find(|&cell| slot.setting_of(cell).is_some_and(|(b, n, _)| (b, n) == (band, name))).unwrap_or_else(|| panic!("wanted a {band} {name} cell on {}'s face", slot.kind().label()))
}

fn band_of(slot: &Slot, name: &str) -> &'static str {
    (0..CELLS).find_map(|cell| slot.setting_of(cell).filter(|(_, n, _)| *n == name).map(|(band, _, _)| band)).unwrap_or_else(|| panic!("wanted a {name} cell on {}'s face", slot.kind().label()))
}

fn area_of(slot: &Slot, cell: usize) -> Rect {
    let points: Vec<(i32, i32)> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| slot.index_at(x, y, VIEW) == Some(cell)).collect();
    let (left, right) = (points.iter().map(|p| p.0).min(), points.iter().map(|p| p.0).max());
    let (top, bottom) = (points.iter().map(|p| p.1).min(), points.iter().map(|p| p.1).max());
    match (left, right, top, bottom) {
        (Some(left), Some(right), Some(top), Some(bottom)) => Rect::new(left, top, right - left + 1, bottom - top + 1),
        _ => panic!("wanted cell {cell} shown on the face"),
    }
}

fn at(area: Rect, third: Third) -> (i32, i32) {
    let x = match third {
        Third::Left => area.x + area.w / 6,
        Third::Middle => area.x + area.w / 2,
        Third::Right => area.x + area.w - 1 - area.w / 6,
    };
    (x, area.y + area.h / 2)
}

fn taken_inputs(slot: &Slot, cell: usize) -> Vec<String> {
    let area = area_of(slot, cell);
    let mut taken = Vec::new();
    for third in [Third::Left, Third::Middle, Third::Right] {
        let (x, y) = at(area, third);
        let mut tried = *slot;
        let mut face = Face::new();
        if tried.down(&mut face, x, y, DEFAULT_BPM, slot) || tried != *slot {
            taken.push(format!("a press on the {third:?} third"));
        }
        tried.up(&mut face, x, y);
        let mut tried = *slot;
        if tried.wheel(&mut Face::new(), x, y, Turn::Notches(1), false, DEFAULT_BPM, slot) || tried.wheel(&mut Face::new(), x, y, Turn::Notches(-1), false, DEFAULT_BPM, slot) || tried != *slot {
            taken.push(format!("a wheel on the {third:?} third"));
        }
        if slot.armable_at(x, y, VIEW).is_some_and(|(_, name)| Some(name) == slot.setting_of(cell).map(|setting| setting.1)) {
            taken.push(format!("an arm on the {third:?} third"));
        }
    }
    for direction in [1, -1] {
        let mut tried = *slot;
        let mut face = Face::new();
        face.pick(cell);
        if tried.nudge(&mut face, direction, false, DEFAULT_BPM, slot) || tried != *slot {
            taken.push(format!("a nudge of {direction}"));
        }
    }
    let mut tried = *slot;
    if tried.restore(cell, slot).is_some() || tried != *slot {
        taken.push(String::from("a reset"));
    }
    let mut face = Face::new().keyed();
    face.pick(cell);
    if slot.begin(&mut face, Some('1')) {
        taken.push(String::from("a typed value"));
    }
    taken
}

fn drawn(slot: &Slot) -> Vec<Fill> {
    let mut list = DrawList::new();
    slot.draw(&Face::new(), &mut list, &Picture::new(), Readings { gauge: 0.0, deepest: 0.0, signal: f32::NEG_INFINITY, strips: Default::default(), spectrum: None, cuts: [0.0; CURVE] });
    list.fills().to_vec()
}

fn written_in(fills: &[Fill], text: &str, within: Rect) -> bool {
    let inked: HashSet<(i32, i32, i32, i32, u8)> = fills.iter().filter(|fill| fill.tone != Tone::Ground).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h, fill.tone as u8)).collect();
    (1..=8).any(|scale| {
        let mut list = DrawList::new();
        list.text(0, 0, text, Tone::Ink100, scale);
        let runs: Vec<Rect> = list.fills().iter().map(|fill| fill.rect).collect();
        let Some(&anchor) = runs.first() else {
            return false;
        };
        inked.iter().filter(|&&(x, y, w, h, _)| (w, h) == (anchor.w, anchor.h) && within.contains(x, y)).any(|&(x, y, _, _, tone)| {
            runs.iter().all(|run| {
                let moved = Rect::new(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h);
                within.intersect(moved) == moved && inked.contains(&(moved.x, moved.y, moved.w, moved.h, tone))
            })
        })
    })
}

fn opened(kind: &str) -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility)], ..Track::audio() }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    taken(&mut app, "tracks/0/rack/end", &format!(r#"{{"kind":"{kind}"}}"#));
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

fn unheard(reply: &str) -> Vec<&str> {
    reply.lines().skip_while(|line| *line != UNHEARD).skip(1).take_while(|line| line.starts_with(' ')).map(str::trim).collect()
}

fn bass_levels_db(slot: &Slot) -> Vec<f64> {
    let side = sine(BASS_HZ, BASS_LEVEL, SWEEP_SECONDS);
    let out = played(slot, &[side.clone(), side]);
    let window = frames(WINDOW_SECONDS);
    (1..out[0].len() / window).map(|at| 20.0 * (amplitude(&out[0][at * window..(at + 1) * window], BASS_HZ) / BASS_LEVEL).log10()).collect()
}

#[test]
fn filter_is_the_kind_between_eq_and_flanger() {
    let at = Kind::ALL.iter().position(|kind| *kind == Kind::Filter).expect("wanted Filter among the kinds");
    assert_eq!((Kind::ALL[at - 1], Kind::ALL[at + 1]), (Kind::Eq, Kind::Flanger), "wanted Filter between EQ and Flanger");
    assert_eq!((Kind::Filter.label(), Kind::Filter.name()), ("Filter", "filter"), "wanted Filter named filter");
}

#[test]
fn a_fresh_filter_holds_both_cuts_off_at_12_db_each_ranging_20_hz_to_20_khz() {
    let fresh = Filter::DEFAULT;
    assert_eq!((fresh.low_cut_hz, fresh.high_cut_hz), (OFF_LOW_HZ, OFF_HIGH_HZ), "wanted a fresh Filter's low cut off at 20 Hz and high cut off at 20 kHz");
    assert_eq!((fresh.low_cut_slope, fresh.high_cut_slope), (Slope::Twelve, Slope::Twelve), "wanted both slopes at 12 dB by default");
    for name in ["LOW CUT", "HIGH CUT"] {
        for (travel, wanted) in [(0.0, OFF_LOW_HZ), (1.0, OFF_HIGH_HZ)] {
            let mut params = Params::Filter(Filter::DEFAULT);
            assert!(params.set_travel("FILTER", name, travel), "wanted {name} among Filter's knobs");
            let Params::Filter(set) = params else { panic!("wanted Filter's params") };
            let got = if name == "LOW CUT" { set.low_cut_hz } else { set.high_cut_hz };
            assert!((got - wanted).abs() < 1e-6, "wanted {name} at travel {travel} to hold {wanted} Hz, got {got}");
        }
    }
    let mut app = opened("filter");
    for (key, wanted) in [("lowCutHz", "20"), ("highCutHz", "20000"), ("lowCutSlopeDb", "\"12\""), ("highCutSlopeDb", "\"12\"")] {
        assert_eq!(value(&mut app, &format!("{ROW}/{key}")).write_at(0), wanted, "wanted a filter added by kind to read {key} as {wanted}");
    }
}

#[test]
fn cuts_off_at_their_ends_pass_the_input_bit_for_bit_at_every_slope_and_wet() {
    let side = noise(1.0);
    let input: Stereo = [side.clone(), side.iter().map(|x| -0.5 * x).collect()];
    for (low_cut_slope, _) in SLOPES {
        for (high_cut_slope, _) in SLOPES {
            for wet in WETS {
                let slot = Slot { wet, ..filter(Filter { low_cut_slope, high_cut_slope, ..Filter::DEFAULT }) };
                let out = played(&slot, &input);
                assert_eq!(same(&out, &input), None, "wanted a Filter with both cuts off, slopes {low_cut_slope:?} and {high_cut_slope:?}, at wet {wet}, to pass its input bit for bit");
            }
        }
    }
}

#[test]
fn each_slope_falls_as_a_butterworth_of_its_order_one_and_two_octaves_past_the_corner() {
    for (slope, order) in SLOPES {
        for octaves in OCTAVES_PAST {
            let below = LOW_CORNER_HZ / 2f64.powf(octaves);
            let low = filter(Filter { low_cut_hz: LOW_CORNER_HZ, low_cut_slope: slope, ..Filter::DEFAULT });
            let (got, wanted) = (level_db(&low, below), butterworth_db(below, LOW_CORNER_HZ, order, true));
            assert!((got - wanted).abs() < SLOPE_WITHIN_DB, "wanted a {slope:?} LOW CUT at {LOW_CORNER_HZ} Hz to take {below} Hz to {wanted:.2} dB, a Butterworth of order {order}, got {got:.2} dB");
            let above = HIGH_CORNER_HZ * 2f64.powf(octaves);
            let high = filter(Filter { high_cut_hz: HIGH_CORNER_HZ, high_cut_slope: slope, ..Filter::DEFAULT });
            let (got, wanted) = (level_db(&high, above), butterworth_db(above, HIGH_CORNER_HZ, order, false));
            assert!((got - wanted).abs() < SLOPE_WITHIN_DB, "wanted a {slope:?} HIGH CUT at {HIGH_CORNER_HZ} Hz to take {above} Hz to {wanted:.2} dB, a Butterworth of order {order}, got {got:.2} dB");
        }
        let per_octave = butterworth_db(LOW_CORNER_HZ / 4.0, LOW_CORNER_HZ, order, true) - butterworth_db(LOW_CORNER_HZ / 2.0, LOW_CORNER_HZ, order, true);
        assert!((per_octave + 6.0 * f64::from(order)).abs() < 0.8 * f64::from(order), "wanted the {slope:?} slope near {} dB an octave past the corner, got {per_octave:.2} dB", -6 * order);
    }
}

#[test]
fn a_cuts_slope_refuses_every_input_while_its_cut_is_off_and_keeps_its_stored_value() {
    for kind in CUT_KINDS {
        for (cut, slope_name, off_hz, on_hz) in CUTS {
            let mut slot = Slot::new(kind);
            let band = band_of(&slot, slope_name);
            slot.assign(band, slope_name, STORED_STEEPNESS).unwrap_or_else(|| panic!("wanted {} {slope_name} assigned", kind.label()));
            slot.assign(band, cut, off_hz).unwrap_or_else(|| panic!("wanted {} {cut} assigned", kind.label()));
            let cell = cell_of(&slot, band, slope_name);
            let taken = taken_inputs(&slot, cell);
            assert!(taken.is_empty(), "wanted {}'s {slope_name} to refuse every input while {cut} is off, took {taken:?}", kind.label());
            assert_eq!(slot.setting_of(cell).map(|setting| setting.2), Some(STORED_STEEPNESS), "wanted {}'s {slope_name} to keep 24 dB while {cut} is off", kind.label());
            let fills = drawn(&slot);
            assert!(written_in(&fills, "OFF", area_of(&slot, cell)), "wanted {}'s {slope_name} strip to read OFF while {cut} is off", kind.label());
            slot.assign(band, cut, on_hz);
            assert_eq!(slot.setting_of(cell).map(|setting| setting.2), Some(STORED_STEEPNESS), "wanted {}'s {slope_name} back at its stored 24 dB once {cut} is on", kind.label());
            assert!(taken_inputs(&slot, cell).iter().any(|input| input.starts_with("a press")), "wanted {}'s {slope_name} to take a press again once {cut} is on", kind.label());
            assert!(written_in(&drawn(&slot), "24 DB", area_of(&slot, cell)), "wanted {}'s {slope_name} strip to read 24 DB once {cut} is on", kind.label());
        }
    }
}

#[test]
fn a_slope_written_while_its_cut_is_off_is_kept_but_not_heard_and_heard_once_the_cut_is_on() {
    let mut app = opened("filter");
    let reply = taken(&mut app, &format!("{ROW}/lowCutSlopeDb"), "\"24\"");
    let lines = unheard(&reply);
    assert!(lines.iter().any(|line| line.starts_with(&format!("{ROW}/lowCutSlopeDb:")) && line.contains(&format!("{ROW}/lowCutHz"))), "wanted lowCutSlopeDb written while the low cut is off listed under {UNHEARD}, naming lowCutHz as what shows it, got {reply}");
    assert_eq!(value(&mut app, &format!("{ROW}/lowCutSlopeDb")).as_str(), Some("24"), "wanted the slope kept at 24 while the cut is off");
    taken(&mut app, &format!("{ROW}/lowCutHz"), "500");
    assert_eq!(value(&mut app, &format!("{ROW}/lowCutSlopeDb")).as_str(), Some("24"), "wanted the stored 24 back once the cut is on");
    let reply = taken(&mut app, &format!("{ROW}/lowCutSlopeDb"), "\"6\"");
    assert!(unheard(&reply).is_empty(), "wanted the slope heard once the cut is on, got {reply}");
    let reply = taken(&mut app, &format!("{ROW}/highCutSlopeDb"), "\"6\"");
    assert!(unheard(&reply).iter().any(|line| line.starts_with(&format!("{ROW}/highCutSlopeDb:"))), "wanted highCutSlopeDb written while the high cut is off listed under {UNHEARD}, got {reply}");
}

#[test]
fn flanger_n_and_phaser_n_play_the_lows_below_their_low_cut_dry_at_full_level() {
    let flanger = |low_cut_hz: f64| Slot { params: Params::FlangerN(FlangerN { low_cut_hz, low_cut_slope: Slope::TwentyFour, ..FlangerN::DEFAULT }), ..Slot::new(Kind::FlangerN) };
    let phaser = |low_cut_hz: f64| one_stage(PhaserNStage { low_cut_hz, low_cut_slope: Slope::TwentyFour, center_hz: PHASER_CENTER_HZ, ..PhaserNStage::DEFAULT });
    for (name, cut, open) in [("Flanger N", flanger(FlangerN::MAX_LOW_CUT_HZ), flanger(OFF_LOW_HZ)), ("Phaser N", phaser(PhaserNStage::MAX_LOW_CUT_HZ), phaser(OFF_LOW_HZ))] {
        let levels = bass_levels_db(&cut);
        let worst = levels.iter().fold(0.0f64, |worst, db| worst.max(db.abs()));
        assert!(worst < DRY_WITHIN_DB, "wanted {name} with LOW CUT at 1 kHz to play a {BASS_HZ} Hz tone dry at full level, within {DRY_WITHIN_DB} dB, got {levels:.2?}");
        let swept = bass_levels_db(&open);
        let moved = swept.iter().fold(0.0f64, |worst, db| worst.max(db.abs()));
        assert!(moved > DRY_WITHIN_DB, "wanted {name} with LOW CUT off to sweep the {BASS_HZ} Hz tone too, so the check above means something, got {swept:.2?}");
    }
}
