use bp::app::{App, Event};
use bp::arp::{Arp, Articulation};
use bp::audio::Audio;
use bp::core::Params;
use bp::core::params::Envelope;
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Aim, Clip, LaneLfo, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use std::f64::consts::TAU;
use support::{BLOCK, CORE_ROW, SAMPLE_RATE, WINDOW, call, core_layer, fixed_ids, midi, remembered};

const SECONDS: usize = 3;
const TOLERANCE: f32 = 0.03;
const HALF_TURN: f64 = 0.5;
const KNOB: f64 = 0.5;
const SWING: f64 = 0.25;
const FIRST_HZ: f64 = 1.0;
const SECOND_HZ: f64 = 2.0;
const TRACK: usize = 0;
const BAND: &str = "OSC 1";
const NAME: &str = "LEVEL";
const LANE_GRID: usize = 64;
const LEVEL_GLIDE: usize = 960;

fn lane(rate_hz: f64, phase: f64, centre: f64) -> LaneLfo {
    LaneLfo { amount: 2.0 * SWING, sync: false, rate_hz, phase, centre, ..LaneLfo::blank(Aim::knob(CORE_ROW, BAND, NAME)) }
}

fn first() -> LaneLfo {
    lane(FIRST_HZ, 0.0, KNOB)
}

fn second() -> LaneLfo {
    lane(SECOND_HZ, 0.0, KNOB)
}

fn opposite() -> LaneLfo {
    lane(FIRST_HZ, HALF_TURN, KNOB)
}

fn project(lanes: Vec<LaneLfo>) -> Project {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.osc1.level = KNOB;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    let mut project = fixed_ids(Project::new());
    project.tracks.truncate(1);
    let track = &mut project.tracks[TRACK];
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(1.0, patch))];
    track.automation.lfos = lanes;
    let notes = vec![Note { pitch: 69, start: 0.0, length: 8.0, velocity: VELOCITY, articulation: Articulation::PLAIN }];
    track.clips.push(Clip { start: 0, length: 8 * TICKS_PER_BEAT, label: String::new(), notes, file: None });
    project
}

fn written(project: &Project) -> String {
    project.to_json().write()
}

fn read_back(project: &Project) -> Project {
    Project::from_json(&json::parse(&written(project)).expect("wanted the song to parse")).expect("wanted the song to read")
}

fn lfos_json(project: &Project) -> Json {
    let parsed = json::parse(&written(project)).expect("wanted the song to parse");
    parsed.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.get(TRACK)).and_then(|track| track.get("lfos")).cloned().unwrap_or(Json::Array(Vec::new()))
}

fn lfos_in_file(project: &Project) -> usize {
    lfos_json(project).as_array().map_or(0, <[Json]>::len)
}

fn kept_first() -> LaneLfo {
    let read = read_back(&project(vec![first()]));
    let lanes = &read.tracks[TRACK].automation.lfos;
    assert_eq!(lanes.len(), 1, "wanted the first LFO alone to read back as one lane, got {lanes:?}");
    lanes[0].clone()
}

fn resumed(project: &Project) -> App {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", written(project))), "wanted the session to resume");
    app.take_requests();
    app
}

fn command(app: &mut App, letter: char) {
    app.event(Event::Key { key: Key::Char(letter), shift: false, command: true, repeat: false });
}

fn agent_landed(lanes: Vec<LaneLfo>) -> Project {
    let mut app = resumed(&project(Vec::new()));
    let args = format!(r#"{{"path":"tracks/{TRACK}/lfos","value":{}}}"#, lfos_json(&project(lanes)).write());
    let reply = call(&mut app, "write", &args);
    assert!(!reply.failed, "wanted the agent's write taken: {args}, got {}", reply.text);
    remembered(&mut app)
}

fn render(project: &Project) -> Vec<f32> {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], &[]);
    audio.play(0.0);
    let frames = SECONDS * SAMPLE_RATE as usize;
    let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut out = Vec::with_capacity(frames);
    while out.len() < frames {
        let n = BLOCK.min(frames - out.len());
        renderer.render(&mut left[..n], &mut right[..n]);
        out.extend_from_slice(&left[..n]);
    }
    out
}

fn envelope(samples: &[f32]) -> Vec<f32> {
    let peaks: Vec<f32> = samples.as_chunks::<WINDOW>().0.iter().map(|window| window.iter().fold(0.0, |peak, s| s.abs().max(peak))).collect();
    let loudest = peaks.iter().copied().fold(0.0, f32::max);
    peaks.iter().map(|peak| peak / loudest).collect()
}

fn at_window(index: usize) -> usize {
    index * WINDOW + WINDOW / 2
}

fn chased(frames: usize, target: impl Fn(f64) -> f64) -> Vec<f64> {
    let first = target(0.0);
    let (mut from, mut to, mut done) = (first, first, LEVEL_GLIDE);
    let mut levels = Vec::with_capacity(frames);
    for step in (0..frames).step_by(LANE_GRID) {
        let aim = target(step as f64 / SAMPLE_RATE);
        if aim != to {
            from += (to - from) * done as f64 / LEVEL_GLIDE as f64;
            (to, done) = (aim, 0);
        }
        for i in 0..LANE_GRID.min(frames - step) {
            let share = (done + i + 1).min(LEVEL_GLIDE);
            levels.push(from + (to - from) * share as f64 / LEVEL_GLIDE as f64);
        }
        done = (done + LANE_GRID).min(LEVEL_GLIDE);
    }
    levels
}

fn window_peaks(levels: &[f64]) -> Vec<f64> {
    levels.chunks_exact(WINDOW).map(|window| window.iter().fold(0.0, |peak, level| level.abs().max(peak))).collect()
}

fn expect_chased(envelope: &[f32], shape: impl Fn(f64) -> f64, from: usize) {
    let peaks = window_peaks(&chased(envelope.len() * WINDOW, shape));
    let loudest = peaks.iter().copied().fold(0.0, f64::max);
    for (index, (got, peak)) in envelope.iter().zip(&peaks).enumerate().skip(from / WINDOW) {
        let (frame, wanted) = (at_window(index), (peak / loudest) as f32);
        assert!((got - wanted).abs() <= TOLERANCE, "wanted level {wanted:.3} of the loudest at frame {frame}, the first swing chased over 20 ms each lane step, got {got:.3}");
    }
}

fn first_swing(seconds: f64) -> f64 {
    KNOB + SWING * (TAU * FIRST_HZ * seconds).sin()
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits())
}

fn expect_same(got: &[f32], wanted: &[f32], what: &str) {
    if let Some(frame) = first_difference(got, wanted) {
        panic!("wanted {what} sample for sample, got different bytes at frame {frame}: {} against {}", got[frame], wanted[frame]);
    }
}

#[test]
fn a_second_lfo_on_one_knob_is_dropped_on_read_and_the_first_is_kept() {
    let doubled = project(vec![first(), second()]);
    assert_eq!(lfos_in_file(&doubled), 2, "wanted the song file to hold both LFOs on {BAND} {NAME}, so reading it has a second to drop");
    let read = read_back(&doubled);
    assert_eq!(read.tracks[TRACK].automation.lfos, vec![kept_first()], "wanted only the first LFO, at {FIRST_HZ} Hz, kept on {BAND} {NAME}");
    assert_eq!(read, read_back(&project(vec![first()])), "wanted the song read back as if it held only its first LFO");
}

#[test]
fn two_rates_on_one_knob_read_back_and_play_the_first_rate_alone() {
    let heard = render(&read_back(&project(vec![first(), second()])));
    expect_chased(&envelope(&heard), first_swing, WINDOW);
    expect_same(&heard, &render(&read_back(&project(vec![first()]))), &format!("the song read with a {SECOND_HZ} Hz LFO after a {FIRST_HZ} Hz one to play as the {FIRST_HZ} Hz LFO alone"));
}

#[test]
fn opposite_phases_no_longer_cancel_and_the_first_swing_is_heard() {
    let read = read_back(&project(vec![first(), opposite()]));
    assert_eq!(read.tracks[TRACK].automation.lfos, vec![kept_first()], "wanted the opposite-phase LFO dropped on read and the first, at phase 0, kept");
    let heard = render(&read);
    expect_chased(&envelope(&heard), first_swing, WINDOW);
    expect_same(&heard, &render(&read_back(&project(vec![first()]))), "the song read with two opposite LFOs to play as the first alone, never cancelling to a flat level");
}

#[test]
fn the_engine_handed_two_lfos_on_one_knob_plays_the_first_alone() {
    let alone = render(&project(vec![first()]));
    for (what, later) in [("a faster second LFO", second()), ("an opposite second LFO", opposite())] {
        let heard = render(&project(vec![first(), later]));
        expect_chased(&envelope(&heard), first_swing, WINDOW);
        expect_same(&heard, &alone, &format!("a track holding the first LFO and {what} to play the first alone, never their sum"));
    }
}

#[test]
fn only_the_first_lanes_centre_is_heard() {
    let reference = render(&project(vec![lane(1.0, 0.0, KNOB), lane(2.0, 0.0, KNOB)]));
    let second_moved = render(&project(vec![lane(1.0, 0.0, KNOB), lane(2.0, 0.0, 0.9)]));
    if let Some(frame) = first_difference(&reference, &second_moved) {
        panic!("wanted the second lane's centre ignored, got different bytes at frame {frame}: {} against {}", reference[frame], second_moved[frame]);
    }
    let first_moved = render(&project(vec![lane(1.0, 0.0, 0.9), lane(2.0, 0.0, KNOB)]));
    assert!(first_difference(&reference, &first_moved).is_some(), "wanted the first lane's centre at 0.9 to lift the level, got the same bytes as at {KNOB}");
}

#[test]
fn an_agent_writing_two_lfos_on_one_knob_keeps_the_first_and_plays_it() {
    assert_eq!(lfos_in_file(&project(vec![first(), second()])), 2,"wanted the agent's write to carry both LFOs on {BAND} {NAME}");
    let landed = agent_landed(vec![first(), second()]);
    assert_eq!(landed.tracks[TRACK].automation.lfos, vec![kept_first()], "wanted the agent's doubled LFOs to land as the first alone, at {FIRST_HZ} Hz");
    assert_eq!(landed, agent_landed(vec![first()]), "wanted the agent's song as if it wrote only the first LFO");
    expect_chased(&envelope(&render(&landed)), first_swing, WINDOW);
}

#[test]
fn pasted_rows_carry_one_lfo_per_knob_the_first() {
    let mut app = resumed(&project(vec![first(), second()]));
    command(&mut app, 'a');
    command(&mut app, 'c');
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    let rack = &pasted.tracks[TRACK].rack;
    let cores: Vec<usize> = (0..rack.len()).filter(|&row| rack[row].is_core()).collect();
    assert_eq!(cores.len(), 2, "wanted the Core pasted beside the original, got rack {rack:?}");
    for row in cores {
        let aim = Aim::knob(row, BAND, NAME);
        let held: Vec<LaneLfo> = pasted.tracks[TRACK].automation.lfos.iter().filter(|lfo| lfo.aim == aim).cloned().collect();
        assert_eq!(held, vec![LaneLfo { aim, ..kept_first() }], "wanted the Core at row {row} to hold one LFO on {BAND} {NAME}, the first at {FIRST_HZ} Hz");
    }
}
