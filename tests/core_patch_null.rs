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
    ("Instruments/Basses/Moss.json", 0x98bf51b154cce66b),
    ("Instruments/Chords/Airy.json", 0x2e1421d2635fe50e),
    ("Instruments/Chords/Beacon.json", 0x9d1b385d4aeec3d2),
    ("Instruments/Chords/Haze.json", 0x163bd3bad15076f6),
    ("Instruments/Chords/Rush.json", 0x6e19d55d8296dcdb),
    ("Instruments/Chords/Summit.json", 0xd1a6fe334f1ba9cb),
    ("Instruments/Plucks/Vista.json", 0x4cba45e804f9933c),
    ("Instruments/Keys/Chapel.json", 0xb6ca7d80b39485b4),
    ("Instruments/Keys/Lumen.json", 0x2f6666b2e9d75989),
    ("Instruments/Keys/Organ.json", 0xc4d0e92269da9092),
    ("Instruments/Leads/Ascent.json", 0x148302fbdac51b8a),
    ("Instruments/Leads/Banshee.json", 0x027e2104023850a8),
    ("Instruments/Leads/Mural.json", 0x295bee5a30803812),
    ("Instruments/Leads/Relay.json", 0x48529d0f11a54766),
    ("Instruments/Leads/Siren.json", 0xdfd639fe6e1f7804),
    ("Instruments/Leads/Spire.json", 0x3cc50d856ee162df),
    ("Instruments/Leads/Square.json", 0xd51959a7f3641941),
    ("Instruments/Leads/Yellow.json", 0x84d3df435a26d992),
    ("Instruments/Plucks/Amber.json", 0x25fe53c1783c10e0),
    ("Instruments/Plucks/Classic.json", 0x7f099bfe5c3873ad),
    ("Instruments/Plucks/Ripple.json", 0x10fb4138d4cd2d3b),
    ("Instruments/Plucks/Skate.json", 0xb84a552f0e81c01a),
    ("Instruments/Plucks/Static.json", 0x805930a2bb52349d),
    ("Instruments/Plucks/Umber.json", 0x746d2920d3740889),
    ("Instruments/Sequences/Acid Spring.json", 0xe39d894ec4673381),
    ("Instruments/Sequences/Aeon.json", 0xae943964c3cff136),
    ("Instruments/Sequences/Blood.json", 0xda3f3bebe876ec70),
    ("Instruments/Sequences/Crushed.json", 0xec1492e5860ed469),
    ("Instruments/Sequences/Dance Floor.json", 0x84a7b96bc7568e85),
    ("Instruments/Sequences/Floating.json", 0xd7070698548bbe56),
    ("Instruments/Sequences/Folder.json", 0x91c3f9dff7031347),
    ("Instruments/Sequences/Glisten.json", 0x8fdf735a26a25255),
    ("Instruments/Sequences/Ibiza.json", 0xceafbfed4737b382),
    ("Instruments/Sequences/Iris.json", 0x47448358e0f6c41c),
    ("Instruments/Sequences/Locked.json", 0x88dfe1f62c9fe1ac),
    ("Instruments/Sequences/Mint.json", 0x000ce93924b077c4),
    ("Instruments/Sequences/Never Sleep.json", 0x796700ceba4d1c69),
    ("Instruments/Sequences/Orbit.json", 0x5bf8355a919e35ba),
    ("Instruments/Sequences/Overcast.json", 0x8271c91c2f011843),
    ("Instruments/Sequences/Radar Click.json", 0xa8f01f05c796a898),
    ("Instruments/Sequences/Release.json", 0x83298baf2d4aec3a),
    ("Instruments/Sequences/Seq Riser.json", 0xba0be84927ea8c80),
    ("Instruments/Sequences/Servo.json", 0x568210e0e30b676d),
    ("Instruments/Sequences/Stargazer I.json", 0xfbe00cabaff1ff2a),
    ("Instruments/Sequences/Summer Fun.json", 0xd45f1b8a0eecdcbe),
    ("Instruments/Sequences/They Know.json", 0x4c88e9db845a8f81),
    ("Instruments/Sequences/Trait.json", 0xb19f8473259e7ae0),
    ("Instruments/Sequences/Wonky Town.json", 0xad621ce499677e34),
    ("Instruments/Sequences/Zero Thru.json", 0x15baf5097766deb7),
    ("Instruments/Effects/Afterburner.json", 0x763cc604d7d9deba),
    ("Instruments/Effects/Approach.json", 0x103ff242df1f9f74),
    ("Instruments/Effects/Aurora.json", 0x67ca73f4f5bd0eaf),
    ("Instruments/Effects/Avalanche.json", 0x4a505b4e7c6de297),
    ("Instruments/Effects/Bellows.json", 0x51f56ac9175780d4),
    ("Instruments/Effects/Brownout.json", 0xed42fa010f8fdeff),
    ("Instruments/Effects/Downdraft.json", 0x8a09b8f6100f4edc),
    ("Instruments/Effects/Escalator.json", 0xe55a095ac099130d),
    ("Instruments/Effects/Geiger.json", 0x26fd56f1ac362393),
    ("Instruments/Effects/Gust.json", 0x254322340df892d3),
    ("Instruments/Effects/Hiss.json", 0x2fe5bb7fbacfe0c5),
    ("Instruments/Effects/Landing.json", 0xcc8fead50262fa20),
    ("Instruments/Effects/Plume.json", 0x3d15a48abcf6cf96),
    ("Instruments/Effects/Plummet.json", 0xe1a24c6230aa557b),
    ("Instruments/Effects/Rocket.json", 0x123d3d27183495f6),
    ("Instruments/Effects/Skyward.json", 0xe59691bc3f8f072a),
    ("Instruments/Effects/Slipstream.json", 0x3270658476994c19),
    ("Instruments/Effects/Surf.json", 0xd4a603a782128237),
    ("Instruments/Effects/Turbine.json", 0xd6ca85f71205d5fe),
    ("Instruments/Effects/Updraft.json", 0x611ab5b5cabe491d),
    ("Instruments/Effects/Vortex.json", 0x7935aa2044b971ee),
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
        Preset::Row(row, _, _) if row.is_core() => track.rack = vec![struck(Arp::DEFAULT), row],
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
