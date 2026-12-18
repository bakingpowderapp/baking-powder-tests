use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::Envelope;
use bp::fx::params::{Compressor, Curve, Eq, Freak, Shape, Utility};
use bp::fx::{Params as FxParams, Slot};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use support::{BLOCK, SAMPLE_RATE, core_layer, midi, peak_of};

const PITCH: u8 = 45;
const LEVEL: f64 = 0.25;
const BEATS: i32 = 16;
const CHANGE: usize = 96 * BLOCK;
const WINDOW: usize = 2400;
const HEARD: usize = CHANGE + 4 * WINDOW + FREAK_SWITCH;
const FREAK_SWITCH: usize = 3840;
const SWITCH: usize = 960;
const CREST: f32 = 0.5;
const APART: f32 = 0.1;
const CONVERGED: f32 = 1e-5;
const INAUDIBLE: f32 = 1e-3;
const DRIVE_DB: f64 = 18.0;
const BOOST_DB: f64 = 6.0;
const CLIP_DB: f64 = -24.0;
const BELL_DB: f64 = 9.0;
const BAND_HZ: f64 = 110.0;
const BAND_Q: f64 = 0.71;
const EQ_BAND: usize = 1;
const THRESHOLD_DB: f64 = -30.0;
const MAKEUP_DB: f64 = 24.0;
const EFFECT: usize = 2;

struct Session {
    audio: Audio,
    renderer: Renderer,
    out: [Vec<f32>; 2],
}

impl Session {
    fn playing(project: &Project) -> Session {
        let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
        renderer.patient();
        renderer.start_workers(0, || None);
        audio.sync(project, None, &[], &[]);
        audio.play(0.0);
        Session { audio, renderer, out: [Vec::new(), Vec::new()] }
    }

    fn to(&mut self, frame: usize) {
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        while self.out[0].len() < frame {
            let n = BLOCK.min(frame - self.out[0].len());
            self.renderer.render(&mut l[..n], &mut r[..n]);
            self.out[0].extend_from_slice(&l[..n]);
            self.out[1].extend_from_slice(&r[..n]);
        }
    }
}

fn heard(first: &Project, edits: &[(usize, &Project)]) -> [Vec<f32>; 2] {
    let mut session = Session::playing(first);
    for (at, project) in edits {
        session.to(*at);
        session.audio.sync(project, None, &[], &[]);
    }
    session.to(HEARD);
    session.out
}

fn sine() -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.phase_random = 0.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn song(params: FxParams) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let track = &mut project.tracks[0];
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, sine())), Row::Effect(Slot { params, ..Slot::new(params.kind()) })];
    let note = Note { pitch: PITCH, start: 0.0, length: BEATS as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    track.clips = vec![Clip { start: 0, length: BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None }];
    project.seed();
    project.identify();
    project
}

fn switched(project: &Project, params: FxParams) -> Project {
    let mut edited = project.clone();
    if let Row::Effect(slot) = &mut edited.tracks[0].rack[EFFECT] {
        slot.params = params;
    }
    edited
}

fn freak(curve: Curve) -> FxParams {
    let mut freak = Freak { band_count: 1, oversample: false, drive_db: DRIVE_DB, ..Freak::DEFAULT };
    freak.bands[0].curve = Some(curve);
    FxParams::Freak(freak)
}

fn utility(limit: bool) -> FxParams {
    FxParams::Utility(Utility { gain_db: BOOST_DB, limit, hard: true, ceiling_db: CLIP_DB, ..Utility::DEFAULT })
}

fn eq(shape: Shape) -> FxParams {
    let mut eq = Eq::DEFAULT;
    let band = &mut eq.bands[EQ_BAND];
    (band.on, band.shape, band.hz, band.gain_db, band.q) = (true, shape, BAND_HZ, BELL_DB, BAND_Q);
    FxParams::Eq(eq)
}

fn compressor(soft_clip: bool) -> FxParams {
    FxParams::Compressor(Compressor { auto: false, soft_clip, threshold_db: THRESHOLD_DB, makeup_db: MAKEUP_DB, ..Compressor::DEFAULT })
}

fn steepest(samples: &[f32]) -> f32 {
    samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

fn assert_no_click(out: &[f32], change: usize, settled: usize, what: &str) {
    let crest = out[change].abs() / peak_of(&out[change - WINDOW..change]);
    assert!(crest > CREST, "{what}: wanted the change at frame {change} to land near a crest, where a step would show, got {crest:.3} of its peak");
    let steady = steepest(&out[change - WINDOW..change]).max(steepest(&out[settled..settled + WINDOW]));
    let (across, at) = (change - 1..settled).map(|frame| ((out[frame + 1] - out[frame]).abs(), frame + 1)).fold((0.0f32, change), |most, next| if next.0 > most.0 { next } else { most });
    assert!(across <= steady, "{what}: wanted no sample-to-sample jump from frame {change} to {settled} larger than the steady sound's largest, {steady}, got {across} at frame {at}");
}

fn switch_heard(from: FxParams, to: FxParams, settles: usize, close: f32, what: &str) {
    let was = song(from);
    let now = switched(&was, to);
    let (before, after, changed) = (heard(&was, &[]), heard(&now, &[]), heard(&was, &[(CHANGE, &now)]));
    let peak = peak_of(&before[0][CHANGE - WINDOW..CHANGE]);
    let apart = (CHANGE - WINDOW..CHANGE).map(|frame| (before[0][frame] - after[0][frame]).abs()).fold(0.0f32, f32::max);
    assert!(apart > APART * peak, "{what}: wanted the switch heard on the sine, the two settings at most {apart} apart against a peak of {peak}");
    for channel in 0..2 {
        let early = (0..CHANGE).find(|&frame| changed[channel][frame] != before[channel][frame]);
        assert!(early.is_none(), "{what}: wanted nothing moved before the switch, first apart at frame {early:?}");
        let (off, at) = (CHANGE + settles..HEARD).map(|frame| ((changed[channel][frame] - after[channel][frame]).abs(), frame)).fold((0.0f32, 0), |most, next| if next.0 > most.0 { next } else { most });
        assert!(off <= close * peak, "{what}: wanted the output {settles} frames after the switch as a unit set that way from the start plays it, within {close} of the sine's peak {peak}, got {off} apart at frame {at}");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + settles, what);
}

#[test]
fn a_freak_curve_switched_while_playing_moves_without_a_jump_and_after_80_ms_plays_as_one_set_that_way() {
    switch_heard(freak(Curve::Soft), freak(Curve::Fold), FREAK_SWITCH, INAUDIBLE, "Freak's curve switched from Soft to Fold");
}

#[test]
fn a_utility_limit_switched_under_hard_clip_while_playing_moves_without_a_jump_and_after_20_ms_plays_as_one_set_that_way() {
    switch_heard(utility(false), utility(true), SWITCH, 0.0, "Utility's LIMIT switched on under HARD CLIP");
}

#[test]
fn an_eq_band_shape_switched_while_playing_moves_without_a_jump_and_after_20_ms_plays_as_one_set_that_way() {
    switch_heard(eq(Shape::Bell), eq(Shape::Notch), SWITCH, CONVERGED, "an EQ band switched from Bell to Notch on the sine");
}

#[test]
fn a_compressor_soft_clip_switched_while_playing_moves_without_a_jump_and_after_20_ms_plays_as_one_set_that_way() {
    switch_heard(compressor(false), compressor(true), SWITCH, 0.0, "the Compressor's SOFT CLIP switched on");
}

#[test]
fn each_effect_given_the_same_settings_again_while_playing_plays_sample_for_sample_as_one_never_touched() {
    for (what, params) in [("Freak", freak(Curve::Fold)), ("Utility", utility(true)), ("EQ", eq(Shape::Notch)), ("Compressor", compressor(true))] {
        let project = song(params);
        let (untouched, resent) = (heard(&project, &[]), heard(&project, &[(CHANGE, &project.clone())]));
        let apart = support::channels_apart(&resent, &untouched);
        assert!(apart == [None, None], "{what}: wanted the same settings sent again to leave the sound sample for sample, first apart at {apart:?}");
    }
}
