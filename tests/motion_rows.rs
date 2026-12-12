use bp::audio::Audio;
use bp::factory::PRESETS;
use bp::json::{self, Json};
use bp::project::{Document, Preset, Project};
use bp::wav::Wave;
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, slice, thread};
use support::{BLOCK, SAMPLE_RATE, frames};

const ROWS: &str = include_str!("motion_rows.json");
const INPUT: &str = "Input";
const SECONDS: f64 = 12.0;
const SEED: u64 = 0x6d6f_7469_6f6e_5eed;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const FULL_SCALE: f64 = 32_767.0;
const CLICK: f64 = 0.5;
const CLICKS: [(f64, [f64; 2]); 8] = [(0.05, [1.0, 1.0]), (0.15, [1.0, 0.0]), (0.25, [0.0, 1.0]), (0.35, [-1.0, -1.0]), (3.0, [1.0, 1.0]), (4.5, [1.0, -1.0]), (7.25, [1.0, 1.0]), (10.75, [1.0, 1.0])];
const BURSTS: [(f64, f64, f64, f64); 3] = [(0.5, 1.5, 0.25, f64::INFINITY), (8.0, 8.05, 0.25, f64::INFINITY), (10.0, 10.5, 0.4, 0.1)];
const CHORD_HZ: [f64; 4] = [110.0, 164.81, 277.18, 415.3];
const CHORD_SECONDS: (f64, f64) = (1.5, 10.0);
const CHORD_LEVEL: f64 = 0.04;
const HARMONICS: usize = 6;
const RIGHT_DETUNE: f64 = 1.001;
const RAMP_SECONDS: f64 = 0.02;
const SWEEP_SECONDS: (f64, f64) = (6.0, 10.0);
const SWEEP_HZ: (f64, f64) = (20.0, 20_000.0);
const SWEEP_LEVEL: f64 = 0.25;

struct Case {
    label: String,
    bpm: f64,
    bank: Option<(String, Option<usize>)>,
    held: Held,
    hash: u64,
}

#[derive(Clone)]
enum Held {
    Row(Json, Vec<Json>),
    Preset(Json),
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

fn ramp(t: f64, (from, to): (f64, f64)) -> f64 {
    if t < from || t >= to { 0.0 } else { ((t - from) / RAMP_SECONDS).min((to - t) / RAMP_SECONDS).min(1.0) }
}

fn chord(t: f64, detune: f64) -> f64 {
    let notes = CHORD_HZ.iter().map(|hz| (1..=HARMONICS).map(|k| (TAU * hz * detune * k as f64 * t).sin() / k as f64).sum::<f64>());
    CHORD_LEVEL * notes.sum::<f64>()
}

fn sweep(t: f64, shift: f64) -> f64 {
    let (from, to) = SWEEP_SECONDS;
    let (low, high) = SWEEP_HZ;
    let rise = (high / low).ln();
    let length = to - from;
    let phase = TAU * low * length / rise * (((t - from) * rise / length).exp() - 1.0);
    SWEEP_LEVEL * (phase + shift).sin()
}

fn input() -> Arc<Wave> {
    let length = frames(SECONDS);
    let mut sides = [vec![0.0f64; length], vec![0.0f64; length]];
    let mut dice = Dice(SEED);
    for frame in 0..length {
        let t = frame as f64 / SAMPLE_RATE;
        let held = ramp(t, CHORD_SECONDS);
        let swept = ramp(t, SWEEP_SECONDS);
        let noise = [dice.signed(), dice.signed()];
        let burst = BURSTS.iter().filter(|(from, to, _, _)| t >= *from && t < *to).map(|(from, _, level, decay)| level * (-(t - from) / decay).exp()).sum::<f64>();
        sides[0][frame] = held * chord(t, 1.0) + swept * sweep(t, 0.0) + burst * noise[0];
        sides[1][frame] = held * chord(t, RIGHT_DETUNE) + swept * sweep(t, TAU / 4.0) + burst * noise[1];
    }
    for (seconds, sides_hit) in CLICKS {
        let frame = frames(seconds);
        for (side, hit) in sides.iter_mut().zip(sides_hit) {
            side[frame] += CLICK * hit;
        }
    }
    let pcm = (0..length).flat_map(|frame| [sides[0][frame], sides[1][frame]]).map(|sample| (sample * FULL_SCALE).round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16).collect();
    Arc::new(Wave::sound(String::from(INPUT), SAMPLE_RATE, 2, pcm))
}

fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(key, value)| (String::from(key), value)).collect())
}

fn on_first_row(lane: &Json) -> Json {
    let Json::Object(fields) = lane else {
        panic!("wanted each LFO lane to be a JSON object");
    };
    Json::Object(fields.iter().map(|(key, value)| (key.clone(), if key == "row" { Json::Number(0.0) } else { value.clone() })).collect())
}

fn song(bpm: f64, rack: Vec<Json>, lfos: Vec<Json>) -> Project {
    let beats = (SECONDS * bpm / 60.0).ceil() + 1.0;
    let clip = object(vec![("startBeat", Json::Number(0.0)), ("lengthBeats", Json::Number(beats)), ("wave", object(vec![("name", Json::from(INPUT))]))]);
    let track = object(vec![("kind", Json::from("audio")), ("name", Json::from(INPUT)), ("rack", Json::Array(rack)), ("lfos", Json::Array(lfos)), ("clips", Json::Array(vec![clip]))]);
    let document = object(vec![("kind", Json::from("project")), ("bpm", Json::Number(bpm)), ("tracks", Json::Array(vec![track]))]);
    match Document::from_json(&document) {
        Some(Document::Project(project)) => project,
        _ => panic!("wanted the wrapped row to open as a song"),
    }
}

fn opened(bpm: f64, held: &Held) -> Project {
    match held {
        Held::Row(row, lfos) => song(bpm, vec![row.clone()], lfos.iter().map(on_first_row).collect()),
        Held::Preset(preset) => {
            let (row, lfos) = match Document::from_json(preset) {
                Some(Document::Preset(Preset::Row(row, chain, lfos))) if chain.is_empty() => (row, lfos),
                _ => panic!("wanted the preset to open as one row"),
            };
            let mut project = song(bpm, Vec::new(), Vec::new());
            project.tracks[0].rack = vec![row];
            project.tracks[0].automation.lfos = lfos;
            project
        }
    }
}

fn fingerprint(left: &[f32], right: &[f32]) -> u64 {
    let mut hash = FNV_OFFSET;
    for sample in left.iter().chain(right) {
        for byte in sample.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

fn hashed(label: &str, project: &Project, input: &Arc<Wave>) -> u64 {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], slice::from_ref(input));
    audio.play(0.0);
    let length = frames(SECONDS);
    let (mut left, mut right) = (Vec::with_capacity(length), Vec::with_capacity(length));
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    while left.len() < length {
        let n = BLOCK.min(length - left.len());
        renderer.render(&mut l[..n], &mut r[..n]);
        left.extend_from_slice(&l[..n]);
        right.extend_from_slice(&r[..n]);
    }
    assert!(left.iter().chain(&right).any(|sample| *sample != 0.0), "{label}: wanted the input heard through the row, got silence");
    fingerprint(&left, &right)
}

fn text<'a>(entry: &'a Json, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Json::as_str)
}

fn cases() -> Vec<Case> {
    let listed = json::parse(ROWS).expect("wanted motion_rows.json to parse");
    let entries = listed.as_array().expect("wanted motion_rows.json to list the rows");
    entries
        .iter()
        .map(|entry| {
            let label = String::from(text(entry, "label").expect("wanted each row labelled"));
            let bpm = entry.get("bpm").and_then(Json::as_f64).unwrap_or_else(|| panic!("{label}: wanted a tempo"));
            let hash = text(entry, "hash").and_then(|hex| u64::from_str_radix(hex.trim_start_matches("0x"), 16).ok()).unwrap_or_else(|| panic!("{label}: wanted a golden hash"));
            let index = entry.get("index").and_then(|index| index.as_index(usize::MAX));
            let bank = text(entry, "bank").map(|name| (String::from(name), index));
            let held = match (entry.get("row"), entry.get("preset")) {
                (Some(row), None) => Held::Row(row.clone(), entry.get("lfos").and_then(Json::as_array).unwrap_or(&[]).to_vec()),
                (None, Some(preset)) => Held::Preset(preset.clone()),
                _ => panic!("{label}: wanted a row or a preset"),
            };
            Case { label, bpm, bank, held, hash }
        })
        .collect()
}

fn in_the_bank(name: &str, index: Option<usize>) -> Held {
    let file_name = |listed: &str| listed.rsplit('/').next().map(String::from);
    let named: Vec<&str> = PRESETS.iter().filter(|(listed, _)| *listed == name).map(|(_, text)| *text).collect();
    let moved: Vec<&str> = PRESETS.iter().filter(|(listed, _)| file_name(listed) == file_name(name)).map(|(_, text)| *text).collect();
    let ((&[text], _) | (&[], &[text])) = (&named[..], &moved[..]) else {
        panic!("wanted {name} in the bank, or one preset of its file name moved to another folder, found {} and {}", named.len(), moved.len());
    };
    let file = json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse"));
    let Some(index) = index else {
        return Held::Preset(file);
    };
    let row = file.get("rack").and_then(Json::as_array).and_then(|rack| rack.get(index)).unwrap_or_else(|| panic!("wanted {name} to hold rack row {index}"));
    let lfos = file.get("lfos").and_then(Json::as_array).unwrap_or(&[]).iter().filter(|lane| lane.get("row").and_then(Json::as_f64) == Some(index as f64)).cloned().collect();
    Held::Row(row.clone(), lfos)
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

fn changed(cases: &[(&Case, Held)]) -> Vec<String> {
    let input = input();
    let heard = side_by_side(cases, |(case, held)| hashed(&case.label, &opened(case.bpm, held), &input));
    cases.iter().zip(heard).filter(|((case, _), got)| *got != case.hash).map(|((case, _), got)| format!("{}: wanted {:#018x}, got {got:#018x}", case.label, case.hash)).collect()
}

#[test]
fn every_saved_motion_row_renders_bit_for_bit_as_before_the_split() {
    let cases = cases();
    let held: Vec<(&Case, Held)> = cases.iter().map(|case| (case, case.held.clone())).collect();
    let changed = changed(&held);
    assert!(changed.is_empty(), "wanted every saved Motion row, opened as saved, to render as before the split, got {} of {} changed:\n{}", changed.len(), cases.len(), changed.join("\n"));
}

#[test]
fn every_bank_row_that_was_a_motion_row_renders_bit_for_bit_as_before_the_split() {
    let cases = cases();
    let banked: Vec<(&Case, Held)> = cases.iter().filter_map(|case| case.bank.as_ref().map(|(name, index)| (case, in_the_bank(name, *index)))).collect();
    let changed = changed(&banked);
    assert!(changed.is_empty(), "wanted every bank row that was a Motion row to render as before the split, got {} of {} changed:\n{}", changed.len(), banked.len(), changed.join("\n"));
}
