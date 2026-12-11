use bp::arp::{Arp, Join, Lane, Pattern};
use bp::audio::{Audio, Renderer};
use bp::core::params::{Lfo, Modulation, Osc};
use bp::core::{FilterMode, Params, Shape, Target};
use bp::factory::PRESETS;
use bp::json;
use bp::project::{Preset, Project, Row, Track, VELOCITY};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{BLOCK, CHORD, SAMPLE_RATE, core_layer, frames, struck};

const HELD_SECONDS: f64 = 2.0;
const TAIL_SECONDS: f64 = 1.0;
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

const BANK_BEFORE_THE_CORE_PATCHES: [(&str, u64); 72] = [
    ("Instruments/Basses/Gas.json", 0x9a35f3e171f5838d),
    ("Instruments/Basses/Growl.json", 0x1c08a56cfbc2c533),
    ("Instruments/Basses/Moss.json", 0xb86e4b7c440c2887),
    ("Instruments/Chords/Airy.json", 0x0de2ef1ef224935c),
    ("Instruments/Chords/Beacon.json", 0x59695a392588787e),
    ("Instruments/Chords/Haze.json", 0x163bd3bad15076f6),
    ("Instruments/Chords/Rush.json", 0x0196432049a5cfeb),
    ("Instruments/Chords/Summit.json", 0xd1a6fe334f1ba9cb),
    ("Instruments/Plucks/Vista.json", 0x528df6914fd579c0),
    ("Instruments/Keys/Chapel.json", 0xca8ea87b2cf2157c),
    ("Instruments/Keys/Lumen.json", 0x51bf4bf8d1a85636),
    ("Instruments/Keys/Organ.json", 0x57ddbd7d0e337c44),
    ("Instruments/Leads/Ascent.json", 0x148302fbdac51b8a),
    ("Instruments/Leads/Banshee.json", 0x7075cad130fe1f5e),
    ("Instruments/Leads/Mural.json", 0x2279cf133933eb21),
    ("Instruments/Leads/Relay.json", 0xba1bdc2b810f8858),
    ("Instruments/Leads/Siren.json", 0x32b841c3afbea89e),
    ("Instruments/Leads/Spire.json", 0xb294752a3b0fd4ee),
    ("Instruments/Leads/Square.json", 0x8d90c8862c477cbc),
    ("Instruments/Leads/Yellow.json", 0x9bd50560c8681299),
    ("Instruments/Plucks/Amber.json", 0x9ea1a6cadfdad185),
    ("Instruments/Plucks/Classic.json", 0xbebdb93fafa70998),
    ("Instruments/Plucks/Ripple.json", 0x993d651848e9ad48),
    ("Instruments/Plucks/Skate.json", 0x7ddddecd715dc506),
    ("Instruments/Plucks/Static.json", 0x2b71fe6c93aae19a),
    ("Instruments/Plucks/Umber.json", 0x718d137873950ef3),
    ("Instruments/Sequences/Acid Spring.json", 0x5a9ad7f43a824fad),
    ("Instruments/Sequences/Aeon.json", 0x93459b403567c2ef),
    ("Instruments/Sequences/Blood.json", 0x9e6be5a111099e17),
    ("Instruments/Sequences/Crushed.json", 0xb6f58c90101b6940),
    ("Instruments/Sequences/Dance Floor.json", 0xe8f9ddc71fffe5e0),
    ("Instruments/Sequences/Floating.json", 0xd7070698548bbe56),
    ("Instruments/Sequences/Folder.json", 0xa160b0cbcda1454d),
    ("Instruments/Sequences/Glisten.json", 0x547be8fa52bcc40e),
    ("Instruments/Sequences/Ibiza.json", 0x6931a191ba3c98f4),
    ("Instruments/Sequences/Iris.json", 0xf6fdad02cd5a4770),
    ("Instruments/Sequences/Locked.json", 0x2e04813f5c254a6b),
    ("Instruments/Sequences/Mint.json", 0x000ce93924b077c4),
    ("Instruments/Sequences/Never Sleep.json", 0x66f2108ca8b06073),
    ("Instruments/Sequences/Orbit.json", 0xdd725e6ad6e62cc8),
    ("Instruments/Sequences/Overcast.json", 0x7b32bd5e5433a2a3),
    ("Instruments/Sequences/Radar Click.json", 0x55bb8656ac726d18),
    ("Instruments/Sequences/Release.json", 0xe7a212c902e99768),
    ("Instruments/Sequences/Seq Riser.json", 0xba0be84927ea8c80),
    ("Instruments/Sequences/Servo.json", 0x1e0ac257d3363a71),
    ("Instruments/Sequences/Stargazer I.json", 0x9dad6ed3ddf95f54),
    ("Instruments/Sequences/Summer Fun.json", 0xd45f1b8a0eecdcbe),
    ("Instruments/Sequences/They Know.json", 0x514c12bdadd8537b),
    ("Instruments/Sequences/Trait.json", 0x51a178996bd2f30c),
    ("Instruments/Sequences/Wonky Town.json", 0x6d73a0c283bd9888),
    ("Instruments/Sequences/Zero Thru.json", 0x15baf5097766deb7),
    ("Instruments/Effects/Afterburner.json", 0x30da54a3f5e939e8),
    ("Instruments/Effects/Approach.json", 0xa850a0f32324a402),
    ("Instruments/Effects/Aurora.json", 0x477d367769aa3c50),
    ("Instruments/Effects/Avalanche.json", 0x161a2456c54b28ef),
    ("Instruments/Effects/Bellows.json", 0x08bd508904eecca0),
    ("Instruments/Effects/Brownout.json", 0x1cf1bffcf9307dbc),
    ("Instruments/Effects/Downdraft.json", 0x58a916d92c4f55cf),
    ("Instruments/Effects/Escalator.json", 0x2ffb790663b64b31),
    ("Instruments/Effects/Geiger.json", 0x4ba6c9254a90c86d),
    ("Instruments/Effects/Gust.json", 0xbad0e0d5b0eb1130),
    ("Instruments/Effects/Hiss.json", 0x950ea617af84ff2a),
    ("Instruments/Effects/Landing.json", 0xa20413fa7ae26826),
    ("Instruments/Effects/Plume.json", 0x6868388bba15481d),
    ("Instruments/Effects/Plummet.json", 0xe17b1f7dccbc6673),
    ("Instruments/Effects/Rocket.json", 0x5293d2a115b06503),
    ("Instruments/Effects/Skyward.json", 0xe59691bc3f8f072a),
    ("Instruments/Effects/Slipstream.json", 0xd72245127b8a9b0a),
    ("Instruments/Effects/Surf.json", 0x36b4cd5d87aa5e27),
    ("Instruments/Effects/Turbine.json", 0xfded0add7e0245d6),
    ("Instruments/Effects/Updraft.json", 0x1b40b3386121af33),
    ("Instruments/Effects/Vortex.json", 0x985898b1ac519b8c),
];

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

pub(crate) fn fingerprint(left: &[f32], right: &[f32]) -> u64 {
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

pub(crate) fn heard(project: &Project) -> (Vec<f32>, Vec<f32>) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], &[]);
    for midi in CHORD {
        audio.note_on(0, midi, VELOCITY);
    }
    audio.play(0.0);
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

pub(crate) fn placed(name: &str, text: &str) -> Option<Project> {
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse as JSON"));
    let preset = Preset::from_json(&json).unwrap_or_else(|| panic!("wanted {name} to read as a preset"));
    let mut track = Track::blank();
    match preset {
        Preset::Rack(sound) if sound.rack.iter().any(Row::is_core) => {
            track.take_sound(sound);
        }
        Preset::Row(row, _) if row.is_core() => track.rack = vec![struck(Arp::DEFAULT), row],
        _ => return None,
    }
    Some(alone(track))
}

pub(crate) fn solo(arp: Arp, patch: Params) -> Project {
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

pub(crate) fn probes() -> [(&'static str, Arp, Params); 8] {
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

fn hashed(project: &Project) -> u64 {
    let (left, right) = heard(project);
    fingerprint(&left, &right)
}

fn fixture_line(name: &str, got: u64) -> String {
    format!("    (\"{name}\", {got:#018x}),")
}

#[test]
fn every_core_preset_in_the_bank_renders_as_it_did_before_the_patches() {
    let listed: Vec<(&str, u64, Project)> = BANK_BEFORE_THE_CORE_PATCHES
        .into_iter()
        .map(|(name, wanted)| {
            let (_, text) = PRESETS.iter().find(|(listed, _)| *listed == name).unwrap_or_else(|| panic!("wanted {name} in the bank, under that name"));
            (name, wanted, placed(name, text).unwrap_or_else(|| panic!("wanted {name} to carry a Core row")))
        })
        .collect();
    let mut changed = Vec::new();
    for ((name, wanted, _), got) in listed.iter().zip(side_by_side(&listed, |(_, _, project)| hashed(project))) {
        if got != *wanted {
            changed.push(fixture_line(name, got));
        }
    }
    assert!(changed.is_empty(), "wanted every listed preset's held chord and tail to hash as it did before the Core patches, got these renders changed, as fixture lines:\n{}", changed.join("\n"));
}

#[test]
fn the_paths_the_patches_touched_render_as_they_did_before() {
    let probes = probes();
    let mut changed = Vec::new();
    for ((name, _, _), got) in probes.iter().zip(side_by_side(&probes, |(_, arp, patch)| hashed(&solo(*arp, *patch)))) {
        match PROBES_BEFORE_THE_CORE_PATCHES.iter().find(|(listed, _)| listed == name) {
            Some((_, wanted)) if *wanted == got => {}
            _ => changed.push(fixture_line(name, got)),
        }
    }
    assert!(changed.is_empty(), "wanted every probe patch to hash as it did before the Core patches, got these renders changed or unlisted, as fixture lines:\n{}", changed.join("\n"));
}
