use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::Envelope;
use bp::fx::params::Utility;
use bp::fx::{Kind, Params as FxParams, Slot};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use std::f64::consts::PI;
use support::{BLOCK, SAMPLE_RATE, amplitude, beat_frame, core_layer, midi, peak_of};

const PITCH: u8 = 45;
const FIFTH: f64 = 7.0;
const LEVEL: f64 = 0.25;
const BEATS: i32 = 16;
const FADE: usize = 960;
const CHANGE: usize = 96 * BLOCK;
const TURN: usize = 2 * BLOCK;
const WINDOW: usize = 2400;
const HEARD: usize = CHANGE + 4 * FADE + 3 * WINDOW;
const BOOST_DB: f64 = 6.0;
const CREST: f32 = 0.5;
const CLOSE: f32 = 1e-6;
const MEMBER: usize = 1;
const LONG_RELEASE_MS: f64 = 30_000.0;
const RINGING: f32 = 1e-4;
const KEPT: f64 = 0.9;
const NEXT_BEAT: usize = 2;
const SHORT: f32 = 0.5;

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

fn sine(tune: f64, release_ms: f64) -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.osc1.tune = tune;
    patch.phase_random = 0.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms, ..Envelope::DEFAULT };
    patch
}

fn played(tune: f64, release_ms: f64, notes: Vec<(f32, f32)>) -> Track {
    let mut track = Track::blank();
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, sine(tune, release_ms)))];
    let notes = notes.into_iter().map(|(start, length)| Note { pitch: PITCH, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }).collect();
    track.clips = vec![Clip { start: 0, length: BEATS * TICKS_PER_BEAT, label: String::new(), notes, file: None }];
    track
}

fn track(tune: f64) -> Track {
    played(tune, Envelope::DEFAULT.release_ms, vec![(0.0, BEATS as f32)])
}

fn ringing(tune: f64) -> Track {
    played(tune, LONG_RELEASE_MS, vec![(0.0, BEATS as f32)])
}

fn hz(tune: f64) -> f64 {
    440.0 * ((f64::from(PITCH) + tune - 69.0) / 12.0).exp2()
}

fn song(tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.tracks = tracks;
    project.seed();
    project.identify();
    project
}

fn grouped(inside: bool) -> Project {
    let mut group = Track::group();
    group.rack = vec![Row::Effect(Slot { params: FxParams::Utility(Utility { gain_db: BOOST_DB, ..Utility::DEFAULT }), ..Slot::new(Kind::Utility) })];
    let member = Track { inside, ..track(0.0) };
    song(vec![group, member, track(FIFTH)])
}

fn moved(project: &Project, inside: bool) -> Project {
    let mut edited = project.clone();
    edited.tracks[MEMBER].inside = inside;
    edited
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

fn rising(frame: usize) -> f32 {
    raised(frame + 1)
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

fn assert_crossfade(got: &[f32], from: &[f32], to: &[f32], start: usize, share: impl Fn(usize) -> f32, frames: usize, close: f32, what: &str) {
    let mut worst = (0.0f32, start);
    for frame in start..start + frames {
        let kept = share(frame - start);
        let off = (got[frame] - (from[frame] * kept + to[frame] * (1.0 - kept))).abs();
        if off > worst.0 {
            worst = (off, frame);
        }
    }
    assert!(worst.0 <= close, "{what}: wanted frames {start} to {} to crossfade by the raised cosine, got {} off at frame {}", start + frames, worst.0, worst.1);
}

fn assert_removal_fades(first: Track, second: Track, removed_at: usize, what: &str) {
    let both = song(vec![first, second]);
    let mut left = both.clone();
    assert!(left.remove_track(removed_at), "wanted a track removed");
    let (pair, alone, removed) = (heard(&both, &[]), heard(&left, &[]), heard(&both, &[(CHANGE, &left)]));
    for channel in 0..2 {
        assert_until(&removed[channel], &pair[channel], CHANGE, "before the removal");
        assert_crossfade(&removed[channel], &pair[channel], &alone[channel], CHANGE, falling, FADE, RINGING, &format!("{what}, its long release barely moving inside the fade"));
        assert_same_from(&removed[channel], &alone[channel], CHANGE + FADE, &format!("{what}: after the removed track's fade, the song without it"));
    }
    assert_no_click(&removed[0], CHANGE, CHANGE + FADE, what);
}

#[test]
fn a_sounding_track_removed_while_playing_fades_out_over_960_frames_and_leaves_the_song_as_if_it_was_never_there() {
    assert_removal_fades(track(0.0), ringing(FIFTH), 1, "the second of two sounding tracks removed");
}

#[test]
fn a_first_track_removed_while_playing_fades_out_while_the_track_taking_its_place_plays_on() {
    assert_removal_fades(ringing(FIFTH), track(0.0), 0, "the first of two sounding tracks removed");
}

#[test]
fn a_track_with_a_short_release_removed_while_playing_still_leaves_without_a_jump() {
    let both = song(vec![track(0.0), played(FIFTH, Envelope::MIN_MS, vec![(0.0, BEATS as f32)])]);
    let mut left = both.clone();
    assert!(left.remove_track(1), "wanted the second track removed");
    let removed = heard(&both, &[(CHANGE, &left)]);
    assert_no_click(&removed[0], CHANGE, CHANGE + FADE, "a track whose Core releases in 1 ms removed");
}

#[test]
fn a_track_removal_undone_inside_its_fade_turns_around_on_the_same_strip_and_its_released_note_rings_on() {
    let both = song(vec![track(0.0), ringing(FIFTH)]);
    let mut left = both.clone();
    assert!(left.remove_track(1), "wanted the second track removed");
    let (pair, alone, undone) = (heard(&both, &[]), heard(&left, &[]), heard(&both, &[(CHANGE, &left), (CHANGE + TURN, &both)]));
    let share = |frame: usize| if frame < TURN { falling(frame) } else { raised(FADE - TURN + frame - TURN + 1) };
    for channel in 0..2 {
        assert_crossfade(&undone[channel], &pair[channel], &alone[channel], CHANGE, share, 2 * TURN, RINGING, "the removed track's fade turned around by the undo");
    }
    let after = CHANGE + 2 * TURN..CHANGE + 2 * TURN + WINDOW;
    let (kept, wanted) = (amplitude(&undone[0][after.clone()], hz(FIFTH)), amplitude(&pair[0][after], hz(FIFTH)));
    assert!(kept > KEPT * wanted, "wanted the undone track's note ringing on through its release at near its level, got {kept} against {wanted}");
    assert_no_click(&undone[0], CHANGE, CHANGE + 2 * TURN, "the second track removed and its removal undone mid-fade");
}

#[test]
fn a_track_removal_undone_inside_its_fade_plays_its_next_note_as_if_never_removed() {
    let notes = (0..BEATS).map(|beat| (beat as f32, SHORT)).collect();
    let both = song(vec![track(0.0), played(FIFTH, Envelope::MIN_MS, notes)]);
    let mut left = both.clone();
    assert!(left.remove_track(1), "wanted the second track removed");
    let (pair, undone) = (heard(&both, &[]), heard(&both, &[(CHANGE, &left), (CHANGE + TURN, &both)]));
    for channel in 0..2 {
        assert_same_from(&undone[channel], &pair[channel], beat_frame(NEXT_BEAT), "from the undone track's next note, the song as never edited");
    }
}

#[test]
fn a_track_moved_into_a_group_crossfades_its_route_over_960_frames_and_settles_as_one_inside_from_the_start() {
    let outside = grouped(false);
    let inside = moved(&outside, true);
    assert_eq!(inside.group_of(MEMBER), Some(0), "wanted the moved track inside the group above it");
    let (direct, routed, changed) = (heard(&outside, &[]), heard(&inside, &[]), heard(&outside, &[(CHANGE, &inside)]));
    let apart = (peak_of(&direct[0][WINDOW..CHANGE]), peak_of(&routed[0][WINDOW..CHANGE]));
    assert!(apart.1 > apart.0 * 1.2, "wanted the group's +6 dB heard on its member, peaks {apart:?}");
    for channel in 0..2 {
        assert_until(&changed[channel], &direct[channel], CHANGE, "before the move into the group");
        assert_crossfade(&changed[channel], &routed[channel], &direct[channel], CHANGE, rising, FADE, CLOSE, "the route's crossfade into the group");
        assert_same_from(&changed[channel], &routed[channel], CHANGE + FADE, "after the route's crossfade, the track inside the group from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + FADE, "a track moved into a +6 dB group");
}

#[test]
fn a_track_moved_out_of_a_group_and_back_inside_the_crossfade_turns_around_and_settles_inside() {
    let inside = grouped(true);
    let outside = moved(&inside, false);
    let (direct, routed, changed) = (heard(&outside, &[]), heard(&inside, &[]), heard(&inside, &[(CHANGE, &outside), (CHANGE + TURN, &inside)]));
    let share = |frame: usize| if frame < TURN { falling(frame) } else { raised(FADE - TURN + frame - TURN + 1) };
    for channel in 0..2 {
        assert_crossfade(&changed[channel], &routed[channel], &direct[channel], CHANGE, share, 2 * TURN, CLOSE, "the route's crossfade turned around");
        assert_same_from(&changed[channel], &routed[channel], CHANGE + 2 * TURN, "after the turned crossfade, the track inside the group as never moved");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + 2 * TURN, "a track moved out of a +6 dB group and back");
}
