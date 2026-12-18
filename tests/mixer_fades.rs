use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::Envelope;
use bp::project::{Aim, Clip, Curve, Node, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use std::f64::consts::PI;
use support::{BLOCK, SAMPLE_RATE, channels_apart, core_layer, midi, peak_of};

const PITCH: u8 = 45;
const FIFTH: f64 = 7.0;
const LEVEL: f64 = 0.25;
const BEATS: i32 = 16;
const FADE: usize = 960;
const GLIDE: usize = 480;
const LANE_STEP: usize = 64;
const CHANGE: usize = 96 * BLOCK;
const TURN: usize = 2 * BLOCK;
const WINDOW: usize = 2400;
const HEARD: usize = CHANGE + 4 * FADE + 3 * WINDOW;
const CREST: f32 = 0.5;
const CLOSE: f32 = 1e-6;
const HALF: f32 = 0.5;
const SEND: f32 = 0.5;
const LOW: f32 = 0.3;
const HIGH: f32 = 0.8;
const RETURN: usize = 0;
const APART: f32 = 0.1;
const SHUT: f32 = 0.0;

struct Session {
    audio: Audio,
    renderer: Renderer,
    out: [Vec<f32>; 2],
}

impl Session {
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

fn heard_soloing(first: (&Project, Option<usize>), edits: &[(usize, &Project, Option<usize>)]) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(first.0, first.1, &[], &[]);
    audio.play(0.0);
    let mut session = Session { audio, renderer, out: [Vec::new(), Vec::new()] };
    for (at, project, solo) in edits {
        session.to(*at);
        session.audio.sync(project, *solo, &[], &[]);
    }
    session.to(HEARD);
    session.out
}

fn heard(first: &Project, edits: &[(usize, &Project)]) -> [Vec<f32>; 2] {
    let edits: Vec<(usize, &Project, Option<usize>)> = edits.iter().map(|(at, project)| (*at, *project, None)).collect();
    heard_soloing((first, None), &edits)
}

fn sine(tune: f64) -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.osc1.tune = tune;
    patch.phase_random = 0.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn track(tune: f64, sounding: bool) -> Track {
    let mut track = Track::blank();
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, sine(tune)))];
    let note = Note { pitch: PITCH, start: 0.0, length: BEATS as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    if sounding {
        track.clips = vec![Clip { start: 0, length: BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None }];
    }
    track
}

fn song(sounding: [bool; 2]) -> Project {
    let mut project = Project::new();
    project.tracks = vec![track(0.0, sounding[0]), track(FIFTH, sounding[1])];
    project.seed();
    project.identify();
    project
}

fn edited(project: &Project, edit: impl FnOnce(&mut Project)) -> Project {
    let mut edited = project.clone();
    edit(&mut edited);
    edited
}

fn flat(aim: Aim, travel: f32) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel, bend: 0.0 }, Node { tick: BEATS * TICKS_PER_BEAT, travel, bend: 0.0 }] }
}

fn raised(at: usize) -> f32 {
    if at == 0 {
        0.0
    } else if at >= FADE {
        1.0
    } else {
        (0.5 - 0.5 * (PI * at as f64 / FADE as f64).cos()) as f32
    }
}

fn falling(frame: usize) -> f32 {
    raised(FADE - 1 - frame)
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

fn assert_same_from(got: &[f32], wanted: &[f32], from: usize, what: &str) {
    let apart = (from..got.len().min(wanted.len())).find(|&frame| got[frame] != wanted[frame]);
    assert!(apart.is_none() && got.len() == wanted.len(), "{what}: wanted the output sample for sample as wanted from frame {from}, first apart at frame {apart:?}: got {:?} wanted {:?}", apart.map(|at| got[at]), apart.map(|at| wanted[at]));
}

fn assert_until(got: &[f32], wanted: &[f32], until: usize, what: &str) {
    let apart = (0..until).find(|&frame| got[frame] != wanted[frame]);
    assert!(apart.is_none(), "{what}: wanted the output sample for sample as wanted up to frame {until}, first apart at frame {apart:?}");
}

fn assert_shares(got: &[f32], parts: [&[f32]; 2], start: usize, frames: usize, share: impl Fn(usize) -> [f32; 2], what: &str) {
    let mut worst = (0.0f32, start);
    for frame in start..start + frames {
        let [a, b] = share(frame - start);
        let off = (got[frame] - (parts[0][frame] * a + parts[1][frame] * b)).abs();
        if off > worst.0 {
            worst = (off, frame);
        }
    }
    assert!(worst.0 <= CLOSE, "{what}: wanted frames {start} to {} to follow the fade's shares, got {} off at frame {}", start + frames, worst.0, worst.1);
}

fn assert_untouched(got: &[Vec<f32>; 2], wanted: &[Vec<f32>; 2], what: &str) {
    let [left, right] = channels_apart(got, wanted);
    assert!(left.is_none() && right.is_none(), "{what}: wanted the song sample for sample as wanted, first apart at frame {left:?} left and {right:?} right");
}

fn assert_heard_apart(was: &[Vec<f32>; 2], now: &[Vec<f32>; 2], what: &str) {
    let (before, after) = (peak_of(&was[0][CHANGE - WINDOW..CHANGE]), peak_of(&now[0][CHANGE - WINDOW..CHANGE]));
    assert!((before - after).abs() > APART * before.max(after), "{what}: wanted the change heard, a peak of {before} against {after}");
}

struct Parts {
    first: [Vec<f32>; 2],
    second: [Vec<f32>; 2],
}

fn parts() -> Parts {
    Parts { first: heard(&song([true, false]), &[]), second: heard(&song([false, true]), &[]) }
}

#[test]
fn a_track_muted_while_playing_fades_out_over_960_frames_of_raised_cosine() {
    let project = song([true, true]);
    let muted = edited(&project, |project| project.tracks[1].mute = true);
    let (Parts { first, second }, steady, changed) = (parts(), heard(&muted, &[]), heard(&project, &[(CHANGE, &muted)]));
    for channel in 0..2 {
        assert_until(&changed[channel], &heard(&project, &[])[channel], CHANGE, "before the mute");
        assert_shares(&changed[channel], [&first[channel], &second[channel]], CHANGE, FADE, |frame| [1.0, falling(frame)], "the muted track's fade");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + FADE, "after the mute's fade, the track muted from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + FADE, "the second track muted");
}

#[test]
fn a_mute_lifted_inside_its_fade_turns_around_and_plays_on_as_if_never_muted() {
    let project = song([true, true]);
    let muted = edited(&project, |project| project.tracks[1].mute = true);
    let (Parts { first, second }, unmuted, changed) = (parts(), heard(&project, &[]), heard(&project, &[(CHANGE, &muted), (CHANGE + TURN, &project)]));
    let share = |frame: usize| [1.0, if frame < TURN { falling(frame) } else { raised(FADE - TURN + frame - TURN + 1) }];
    for channel in 0..2 {
        assert_shares(&changed[channel], [&first[channel], &second[channel]], CHANGE, 2 * TURN, share, "the mute's fade turned around");
        assert_same_from(&changed[channel], &unmuted[channel], CHANGE + 2 * TURN, "after the turned fade came back up, the track as never muted");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + 2 * TURN, "the second track muted and unmuted mid-fade");
}

#[test]
fn a_track_muted_or_another_soloed_before_play_is_silent_from_the_first_sample() {
    let project = song([true, true]);
    let alone = heard(&song([true, false]), &[]);
    assert_untouched(&heard(&edited(&project, |project| project.tracks[1].mute = true), &[]), &alone, "the second track muted before play, against the first alone");
    assert_untouched(&heard(&edited(&project, |project| project.tracks[0].solo = true), &[]), &alone, "the first track soloed before play, against the first alone");
}

#[test]
fn a_track_soloed_while_playing_fades_the_others_out_over_960_frames_and_settles_as_one_soloed_before_play() {
    let project = song([true, true]);
    let soloed = edited(&project, |project| project.tracks[0].solo = true);
    let (Parts { first, second }, steady, changed) = (parts(), heard(&soloed, &[]), heard(&project, &[(CHANGE, &soloed)]));
    for channel in 0..2 {
        assert_shares(&changed[channel], [&first[channel], &second[channel]], CHANGE, FADE, |frame| [1.0, falling(frame)], "the unsoloed track's fade");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + FADE, "after the solo's fade, the track soloed from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + FADE, "the first track soloed");
}

#[test]
fn a_return_soloed_while_playing_fades_over_960_frames_and_settles_as_one_soloed_before_play() {
    let project = edited(&song([true, true]), |project| project.tracks[0].sends[RETURN] = SEND);
    let (steady, changed) = (heard_soloing((&project, Some(RETURN)), &[]), heard_soloing((&project, None), &[(CHANGE, &project, Some(RETURN))]));
    let unsoloed = heard(&project, &[]);
    assert!(peak_of(&steady[0]) > 0.0 && peak_of(&steady[0][WINDOW..]) < peak_of(&unsoloed[0][WINDOW..]), "wanted the return soloed to hear the first track's send alone, quieter than the whole song");
    for channel in 0..2 {
        assert_until(&changed[channel], &unsoloed[channel], CHANGE, "before the return solo");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + FADE, "after the return solo's fade, the return soloed from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + FADE, "the return soloed");
}

#[test]
fn a_fader_set_while_playing_glides_in_a_straight_line_over_480_frames_and_settles_as_one_set_before_play() {
    let project = song([true, true]);
    let lowered = edited(&project, |project| project.tracks[0].gain = HALF);
    let (Parts { first, second }, steady, changed) = (parts(), heard(&lowered, &[]), heard(&project, &[(CHANGE, &lowered)]));
    let line = |frame: usize| [1.0 + (HALF - 1.0) * frame as f32 / GLIDE as f32, 1.0];
    for channel in 0..2 {
        assert_shares(&changed[channel], [&first[channel], &second[channel]], CHANGE, GLIDE, line, "the fader's glide");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + GLIDE, "after the fader's glide, the gain set from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + GLIDE, "the first track's fader halved");
}

#[test]
fn a_fader_set_before_play_holds_from_the_first_sample() {
    let lowered = heard(&edited(&song([true, true]), |project| project.tracks[0].gain = HALF), &[]);
    let Parts { first, second } = parts();
    for channel in 0..2 {
        assert_shares(&lowered[channel], [&first[channel], &second[channel]], 0, GLIDE, |_| [HALF, 1.0], "the first frames of a track halved before play");
    }
}

#[test]
fn a_send_set_while_playing_glides_over_480_frames_and_settles_as_one_set_before_play() {
    let project = song([true, true]);
    let sent = edited(&project, |project| project.tracks[0].sends[RETURN] = SEND);
    let (steady, changed) = (heard(&sent, &[]), heard(&project, &[(CHANGE, &sent)]));
    assert_heard_apart(&heard(&project, &[]), &steady, "a send of the first track into a plain return");
    for channel in 0..2 {
        assert_until(&changed[channel], &heard(&project, &[])[channel], CHANGE, "before the send");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + GLIDE, "after the send's glide, the send set from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + GLIDE, "the first track's send raised from nothing");
}

#[test]
fn a_send_taken_to_nothing_while_playing_glides_down_and_settles_as_no_send() {
    let plain = song([true, true]);
    let sent = edited(&plain, |project| project.tracks[0].sends[RETURN] = SEND);
    let (steady, changed) = (heard(&plain, &[]), heard(&sent, &[(CHANGE, &plain)]));
    for channel in 0..2 {
        assert_same_from(&changed[channel], &steady[channel], CHANGE + GLIDE, "after the send's glide to nothing, the song with no send");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + GLIDE, "the first track's send taken to nothing");
}

#[test]
fn a_gain_lane_edited_while_playing_lifts_the_jump_away_over_480_frames_and_settles_as_the_new_lane() {
    let high = edited(&song([true, true]), |project| project.tracks[0].automation.curves = vec![flat(Aim::Gain, HIGH)]);
    let low = edited(&high, |project| project.tracks[0].automation.curves = vec![flat(Aim::Gain, LOW)]);
    let (before, steady, changed) = (heard(&high, &[]), heard(&low, &[]), heard(&high, &[(CHANGE, &low)]));
    assert_heard_apart(&before, &steady, "the first track's gain lane lowered");
    for channel in 0..2 {
        assert_until(&changed[channel], &before[channel], CHANGE, "before the lane edit");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + GLIDE + LANE_STEP, "after the lift falls away, the edited lane as played from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + GLIDE + LANE_STEP, "the first track's gain lane lowered under the playhead");
}

#[test]
fn a_send_lane_added_while_playing_lifts_from_the_set_send_over_480_frames_and_settles_as_the_lane() {
    let sent = edited(&song([true, true]), |project| project.tracks[0].sends[RETURN] = SEND);
    let laned = edited(&sent, |project| project.tracks[0].automation.curves = vec![flat(Aim::Send(RETURN), SHUT)]);
    let (steady, changed) = (heard(&laned, &[]), heard(&sent, &[(CHANGE, &laned)]));
    assert_heard_apart(&heard(&sent, &[]), &steady, "the send lane against the set send");
    for channel in 0..2 {
        assert_until(&changed[channel], &heard(&sent, &[])[channel], CHANGE, "before the send lane");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + GLIDE + LANE_STEP, "after the lift falls away, the send lane as played from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + GLIDE + LANE_STEP, "a send lane added to the first track's send");
}

#[test]
fn switching_a_silent_tracks_mute_fader_send_and_gain_lane_while_playing_leaves_the_song_sample_for_sample() {
    let project = song([true, false]);
    let unedited = heard(&project, &[]);
    let edits: [(&str, fn(&mut Project)); 4] = [
        ("muted", |project| project.tracks[1].mute = true),
        ("its fader halved", |project| project.tracks[1].gain = HALF),
        ("given a send", |project| project.tracks[1].sends[RETURN] = SEND),
        ("its gain lane added", |project| project.tracks[1].automation.curves = vec![flat(Aim::Gain, LOW)]),
    ];
    for (what, edit) in edits {
        let changed = edited(&project, edit);
        assert_untouched(&heard(&project, &[(CHANGE, &changed), (CHANGE + TURN, &project)]), &unedited, &format!("the silent second track {what} and set back while playing"));
    }
}
