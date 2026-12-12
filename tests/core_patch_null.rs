use bp::arp::{Arp, Join, Lane, Pattern};
use bp::audio::{Audio, Renderer};
use bp::core::params::{Lfo, Modulation, Osc};
use bp::core::{FilterMode, Params, Shape, Target};
use bp::factory::PRESETS;
use bp::json;
use bp::project::{Preset, Project, Row, Track, VELOCITY};
use support::{AUDIBLE, BLOCK, CHORD, SAMPLE_RATE, core_layer, frames, peak_of, struck};

const HELD_SECONDS: f64 = 2.0;
const TAIL_SECONDS: f64 = 1.0;
const KEY: u8 = 60;
const LISTENED_SECONDS: f64 = 0.25;
const SLOWEST_SECONDS: f64 = 4.0;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const KEY_HZ: f64 = 261.6256;
const RESONANCE: f64 = 0.9;
const DETUNE_CENTS: f64 = 10.0;
const FIFTH: f64 = 7.0;
const LINEAR_FM: f64 = 0.3;
const TWO_OCTAVES: f64 = 24.0;
const CHAOS_HZ: f64 = 2.0;
const CHAOS_AMOUNT: f64 = 0.3;
const TWO_VOICES: usize = 2;
const STEP_MS: f64 = 250.0;
const FULL: i8 = 100;

const PROBES_BEFORE_THE_CORE_PATCHES: [(&str, u64); 8] = [
    ("a chaos LFO on pitch", 0x90365813201cd309),
    ("a comb on one copy", 0xc35aec18e00c0be9),
    ("a comb on two copies spread from the start", 0x78200a8df0efbb68),
    ("hard sync without FM", 0xc8f6f5b79f68901d),
    ("hard sync under linear FM", 0xde913d9cd2fc9b09),
    ("tuned two octaves up", 0x335b18c1c91a2bb5),
    ("a chord on two voices at one velocity", 0xabc105405de8cf7d),
    ("a same-pitch tie that keeps its mod", 0xf8aa8ecd341ef001),
];

fn fingerprint(left: &[f32], right: &[f32]) -> u64 {
    let mut hash = FNV_OFFSET;
    for sample in left.iter().chain(right) {
        for byte in sample.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

fn render(renderer: &mut Renderer, left: &mut Vec<f32>, right: &mut Vec<f32>, end: usize) {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    while left.len() < end {
        let n = BLOCK.min(end - left.len());
        renderer.render(&mut l[..n], &mut r[..n]);
        left.extend_from_slice(&l[..n]);
        right.extend_from_slice(&r[..n]);
    }
}

fn open(project: &Project, keys: &[u8]) -> (Audio, Renderer) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], &[]);
    for &midi in keys {
        audio.note_on(0, midi, VELOCITY);
    }
    audio.play(0.0);
    (audio, renderer)
}

fn heard(project: &Project) -> (Vec<f32>, Vec<f32>) {
    let (audio, mut renderer) = open(project, &CHORD);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    render(&mut renderer, &mut left, &mut right, frames(HELD_SECONDS));
    for midi in CHORD {
        audio.note_off(0, midi);
    }
    render(&mut renderer, &mut left, &mut right, frames(HELD_SECONDS + TAIL_SECONDS));
    (left, right)
}

fn alone(track: Track) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = track;
    project
}

fn placed(name: &str, text: &str) -> Option<Project> {
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse as JSON"));
    let preset = Preset::from_json(&json).unwrap_or_else(|| panic!("wanted {name} to read as a preset"));
    let mut track = Track::blank();
    match preset {
        Preset::Rack(sound) if sound.rack.iter().any(Row::is_core) => {
            track.take_sound(sound);
        }
        Preset::Row(row, _, _) if row.is_core() => track.rack = vec![struck(Arp::DEFAULT), row],
        _ => return None,
    }
    Some(alone(track))
}

fn solo(arp: Arp, patch: Params) -> Project {
    let mut track = Track::blank();
    track.rack = vec![struck(arp), Row::Core(core_layer(1.0, patch))];
    alone(track)
}

fn chaos_on_pitch() -> Params {
    let mut patch = Params::DEFAULT;
    patch.motion.lfo1 = Lfo { target: Target::Pitch, amount: CHAOS_AMOUNT, shape: Shape::Chaos, rate_hz: CHAOS_HZ, ..Lfo::DEFAULT };
    patch
}

fn comb(unison: usize, width: f64) -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1 = Osc { unison, detune: DETUNE_CENTS, width, ..Osc::with_level(1.0) };
    patch.filter.on = true;
    patch.filter.mode = FilterMode::Comb;
    patch.filter.cutoff_hz = KEY_HZ;
    patch.filter.resonance = RESONANCE;
    patch
}

fn synced(fm: f64, linear_fm: bool) -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1 = Osc { levels: [0.0, 0.0, 0.0, 1.0], tune: FIFTH, sync: true, fm, linear_fm, ..Osc::with_level(1.0) };
    patch.osc2 = Osc { levels: [0.0, 0.0, 1.0, 0.0], ..Osc::with_level(0.0) };
    patch
}

fn two_octaves_up() -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.tune = TWO_OCTAVES;
    patch
}

fn two_voices() -> Params {
    let mut patch = Params::DEFAULT;
    patch.voices = TWO_VOICES;
    patch
}

fn level_mod() -> Params {
    let mut patch = Params::DEFAULT;
    patch.modulation = Modulation { level1: 1.0, ..Modulation::DEFAULT };
    patch
}

fn tied_at_one_mod() -> Arp {
    let mut pattern = Pattern::DEFAULT;
    pattern.set_length(2);
    for step in 0..2 {
        pattern.set(Lane::Mod, step, FULL);
        pattern.set(Lane::Gate, step, FULL);
    }
    pattern.set_join(1, Join::Tie);
    Arp { on: true, stepped: true, sync: false, time_ms: STEP_MS, pattern, ..Arp::DEFAULT }
}

fn probes() -> [(&'static str, Arp, Params); 8] {
    [
        ("a chaos LFO on pitch", Arp::DEFAULT, chaos_on_pitch()),
        ("a comb on one copy", Arp::DEFAULT, comb(1, 0.0)),
        ("a comb on two copies spread from the start", Arp::DEFAULT, comb(2, 1.0)),
        ("hard sync without FM", Arp::DEFAULT, synced(0.0, false)),
        ("hard sync under linear FM", Arp::DEFAULT, synced(LINEAR_FM, true)),
        ("tuned two octaves up", Arp::DEFAULT, two_octaves_up()),
        ("a chord on two voices at one velocity", Arp::DEFAULT, two_voices()),
        ("a same-pitch tie that keeps its mod", tied_at_one_mod(), level_mod()),
    ]
}

fn hashed(project: &Project) -> u64 {
    let (left, right) = heard(project);
    fingerprint(&left, &right)
}

fn fixture_line(name: &str, got: u64) -> String {
    format!("    (\"{name}\", {got:#018x}),")
}

fn listened(project: &Project) -> f32 {
    let (_audio, mut renderer) = open(project, &[KEY]);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        let end = left.len() + frames(LISTENED_SECONDS);
        render(&mut renderer, &mut left, &mut right, end);
        let peak = if left.iter().chain(&right).all(|sample| sample.is_finite()) { peak_of(&left).max(peak_of(&right)) } else { f32::NAN };
        if peak.is_nan() || peak > AUDIBLE || end >= frames(SLOWEST_SECONDS) {
            return peak;
        }
    }
}

#[test]
fn every_core_preset_in_the_bank_sounds_when_a_key_is_struck() {
    let bank: Vec<(&str, f32)> = PRESETS.into_iter().filter_map(|(name, text)| Some((name, listened(&placed(name, text)?)))).collect();
    assert!(!bank.is_empty(), "wanted presets with a Core row in the bank");
    let faults: Vec<String> = bank.iter().filter(|(_, peak)| peak.is_nan() || *peak <= AUDIBLE).map(|(name, peak)| format!("{name}: a peak of {peak}")).collect();
    assert!(faults.is_empty(), "wanted every Core preset in the bank heard within {SLOWEST_SECONDS} s of a key struck, every sample until then finite, got {} of {} silent or not finite:\n{}", faults.len(), bank.len(), faults.join("\n"));
}

#[test]
fn the_paths_the_patches_touched_render_as_they_did_before() {
    let probes = probes();
    let mut changed = Vec::new();
    for (name, arp, patch) in &probes {
        let got = hashed(&solo(*arp, *patch));
        match PROBES_BEFORE_THE_CORE_PATCHES.iter().find(|(listed, _)| listed == name) {
            Some((_, wanted)) if *wanted == got => {}
            _ => changed.push(fixture_line(name, got)),
        }
    }
    assert!(changed.is_empty(), "wanted every probe patch to hash as it did before the Core patches, got these renders changed or unlisted, as fixture lines:\n{}", changed.join("\n"));
}
