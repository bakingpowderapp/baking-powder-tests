use bp::audio::Audio;
use bp::factory::PRESETS;
use bp::json;
use bp::project::{Document, Preset, Project};
use bp::wav::Wave;
use std::f64::consts::TAU;
use std::slice;
use std::sync::Arc;
use support::{BLOCK, SAMPLE_RATE, frames};

const FOLDER: &str = "Effects/Chorus/";
const SONG: &str = r#"{"kind": "project", "bpm": 96, "tracks": [{"kind": "audio", "name": "Input", "rack": [], "clips": [{"startBeat": 0, "lengthBeats": 21, "wave": {"name": "Input"}}]}]}"#;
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

const CHORUS_PRESET_SOUNDS: [(&str, u64); 2] = [
    ("Effects/Chorus/Stereo Widener 1.json", 0x22d4e029ad8450de),
    ("Effects/Chorus/Stereo Widener 2.json", 0xa211425f4148b5ad),
];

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

fn on_the_input(name: &str, text: &str) -> Project {
    let Some(Preset::Row(row, chain, lfos)) = json::parse(text).as_ref().and_then(Preset::from_json) else {
        panic!("wanted {name} to read as a row preset");
    };
    let Some(Document::Project(mut project)) = json::parse(SONG).as_ref().and_then(Document::from_json) else {
        panic!("wanted the song that plays the input to open");
    };
    project.tracks[0].rack = [vec![row], chain].concat();
    project.tracks[0].automation.lfos = lfos;
    project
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

fn hashed(project: &Project, input: &Arc<Wave>) -> u64 {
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
    fingerprint(&left, &right)
}

#[test]
fn every_chorus_preset_in_the_bank_keeps_its_sound() {
    let input = input();
    let heard: Vec<(&str, u64)> = PRESETS.into_iter().filter(|(name, _)| name.starts_with(FOLDER)).map(|(name, text)| (name, hashed(&on_the_input(name, text), &input))).collect();
    let changed: Vec<String> = heard.iter().filter(|fixture| !CHORUS_PRESET_SOUNDS.contains(fixture)).map(|(name, got)| format!("    (\"{name}\", {got:#018x}),")).collect();
    assert!(changed.is_empty(), "wanted every preset in {FOLDER}, as saved, on {SECONDS} s of clicks, noise, a chord and a sweep to hash as listed in CHORUS_PRESET_SOUNDS, a line pasted only where the sound was changed on purpose or the preset is new, got these changed or unlisted, as fixture lines:\n{}", changed.join("\n"));
    let gone: Vec<&str> = CHORUS_PRESET_SOUNDS.into_iter().map(|(listed, _)| listed).filter(|listed| heard.iter().all(|(name, _)| name != listed)).collect();
    assert!(gone.is_empty(), "wanted every listed Chorus preset in the bank under its name, got none for {gone:?}");
}
