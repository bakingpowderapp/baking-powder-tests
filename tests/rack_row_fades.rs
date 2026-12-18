use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, CoreSolo, Renderer};
use bp::core::Params;
use bp::core::params::Envelope;
use bp::fx::params::Utility;
use bp::fx::{Kind, Params as FxParams, Slot};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use std::f64::consts::PI;
use support::{BLOCK, SAMPLE_RATE, channels_apart, core_layer, midi, peak_of};

const PITCH: u8 = 45;
const FIFTH: f64 = 7.0;
const LEVEL: f64 = 0.25;
const BEATS: i32 = 16;
const FADE: usize = 960;
const CHANGE: usize = 96 * BLOCK;
const TURN: usize = 2 * BLOCK;
const WINDOW: usize = 2400;
const HEARD: usize = CHANGE + 6 * FADE + 3 * WINDOW;
const BOOST_DB: f64 = 6.0;
const CLIP_DB: f64 = -24.0;
const CREST: f32 = 0.5;
const CLOSE: f32 = 1e-6;
const SMALL_DB: f64 = 0.6;
const MANY: usize = 12;
const CORE: usize = 1;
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

fn soloed(project: &Project, first: Option<CoreSolo>, edits: &[(usize, Option<CoreSolo>)]) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[first], &[]);
    audio.play(0.0);
    let mut session = Session { audio, renderer, out: [Vec::new(), Vec::new()] };
    for (at, solo) in edits {
        session.to(*at);
        session.audio.sync(project, None, &[*solo], &[]);
    }
    session.to(HEARD);
    session.out
}

fn sine(tune: f64) -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.osc1.tune = tune;
    patch.phase_random = 0.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn utility(gain_db: f64) -> Row {
    Row::Effect(Slot { params: FxParams::Utility(Utility { gain_db, ..Utility::DEFAULT }), ..Slot::new(Kind::Utility) })
}

fn clipper() -> Row {
    Row::Effect(Slot { params: FxParams::Utility(Utility { limit: true, hard: true, ceiling_db: CLIP_DB, ..Utility::DEFAULT }), ..Slot::new(Kind::Utility) })
}

fn track(rows: Vec<Row>, sounding: bool) -> Track {
    let mut track = Track::blank();
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, sine(0.0)))];
    track.rack.extend(rows);
    let note = Note { pitch: PITCH, start: 0.0, length: BEATS as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    if sounding {
        track.clips = vec![Clip { start: 0, length: BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None }];
    }
    track
}

fn song(tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.tracks = tracks;
    project.seed();
    project.identify();
    project
}

fn one(rows: Vec<Row>) -> Project {
    song(vec![track(rows, true)])
}

fn edited(project: &Project, edit: impl FnOnce(&mut Vec<Row>)) -> Project {
    let mut edited = project.clone();
    edit(&mut edited.tracks[0].rack);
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
    assert!(crest > CREST, "{what}: wanted the change at frame {change} to land near a crest of the sine, where a step would show, got {crest:.3} of its peak");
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

fn assert_crossfade(got: &[f32], from: &[f32], to: &[f32], start: usize, share: impl Fn(usize) -> f32, frames: usize, what: &str) {
    let mut worst = (0.0f32, start);
    for frame in start..start + frames {
        let kept = share(frame - start);
        let wanted = from[frame] * kept + to[frame] * (1.0 - kept);
        let off = (got[frame] - wanted).abs();
        if off > worst.0 {
            worst = (off, frame);
        }
    }
    assert!(worst.0 <= CLOSE, "{what}: wanted frames {start} to {} to crossfade by the raised cosine, got {} off at frame {}", start + frames, worst.0, worst.1);
}

fn assert_untouched(got: &[Vec<f32>; 2], wanted: &[Vec<f32>; 2], what: &str) {
    let [left, right] = channels_apart(got, wanted);
    assert!(left.is_none() && right.is_none(), "{what}: wanted the song sample for sample as it plays unedited, first apart at frame {left:?} left and {right:?} right");
}

#[test]
fn an_effect_row_removed_while_playing_fades_out_over_960_frames_of_raised_cosine() {
    let with = one(vec![utility(BOOST_DB)]);
    let without = edited(&with, |rack| { rack.remove(EFFECT); });
    let (wet, dry, removed) = (heard(&with, &[]), heard(&without, &[]), heard(&with, &[(CHANGE, &without)]));
    for channel in 0..2 {
        assert_until(&removed[channel], &wet[channel], CHANGE, "before the removal");
        assert_crossfade(&removed[channel], &wet[channel], &dry[channel], CHANGE, falling, FADE, "the removed row's fade");
        assert_same_from(&removed[channel], &dry[channel], CHANGE + FADE, "after the removed row's fade, the rack without it");
    }
    assert_no_click(&removed[0], CHANGE, CHANGE + FADE, "a +6 dB Utility removed");
}

#[test]
fn an_effect_row_removal_undone_inside_its_fade_turns_around_and_plays_on_as_if_never_removed() {
    let with = one(vec![utility(BOOST_DB)]);
    let without = edited(&with, |rack| { rack.remove(EFFECT); });
    let (wet, dry, undone) = (heard(&with, &[]), heard(&without, &[]), heard(&with, &[(CHANGE, &without), (CHANGE + TURN, &with)]));
    let share = |frame: usize| if frame < TURN { falling(frame) } else { raised(FADE - TURN + frame - TURN + 1) };
    for channel in 0..2 {
        assert_crossfade(&undone[channel], &wet[channel], &dry[channel], CHANGE, share, 2 * TURN, "the removed row's fade turned around by the undo");
        assert_same_from(&undone[channel], &wet[channel], CHANGE + 2 * TURN, "after the undone removal's fade came back up, the running row");
    }
    assert_no_click(&undone[0], CHANGE, CHANGE + 2 * TURN, "a +6 dB Utility removed and its removal undone mid-fade");
}

#[test]
fn an_effect_row_added_while_playing_fades_in_from_its_input_over_960_frames() {
    let with = one(vec![utility(BOOST_DB)]);
    let without = edited(&with, |rack| { rack.remove(EFFECT); });
    let (wet, dry, added) = (heard(&with, &[]), heard(&without, &[]), heard(&without, &[(CHANGE, &with)]));
    for channel in 0..2 {
        assert_until(&added[channel], &dry[channel], CHANGE, "before the row is added");
        assert_crossfade(&added[channel], &wet[channel], &dry[channel], CHANGE, rising, FADE, "the added row's fade in");
        assert_same_from(&added[channel], &wet[channel], CHANGE + FADE, "after the added row's fade in, the rack holding it from the start");
    }
    assert_no_click(&added[0], CHANGE, CHANGE + FADE, "a +6 dB Utility added");
}

#[test]
fn an_effect_row_moved_while_playing_fades_out_where_it_was_and_in_where_it_lands_in_series_never_louder_or_steeper_than_two_partial_passes_then_plays_as_placed() {
    let before = one(vec![utility(BOOST_DB), clipper()]);
    let after = edited(&before, |rack| rack.swap(EFFECT, EFFECT + 1));
    let (dry, first, placed, moved) = (heard(&one(Vec::new()), &[]), heard(&before, &[]), heard(&after, &[]), heard(&before, &[(CHANGE, &after)]));
    let loudness = |out: &[f32]| peak_of(&out[CHANGE - WINDOW..CHANGE]);
    assert!(loudness(&placed[0]) > 1.5 * loudness(&first[0]), "wanted the boost after the clipper louder than the boost into it, got peaks {} and {}", loudness(&placed[0]), loudness(&first[0]));
    let crest = moved[0][CHANGE].abs() / loudness(&moved[0]);
    assert!(crest > CREST, "wanted the move to begin near a crest of the sine, where a hard switch would show, got {crest:.3} of its peak");
    let boost = 10f64.powf(BOOST_DB / 20.0) as f32 - 1.0;
    let passes = |frame: usize| if frame == 0 { (1.0 + boost, 1.0) } else { (1.0 + falling(frame - 1) * boost, 1.0 + rising(frame - 1) * boost) };
    let (sine, peak) = (steepest(&dry[0][CHANGE - WINDOW..CHANGE]), loudness(&dry[0]));
    for channel in 0..2 {
        let (x, z) = (&dry[channel], &moved[channel]);
        assert_until(z, &first[channel], CHANGE, "before the move");
        for frame in 0..FADE {
            let (leaving, landing) = passes(frame + 1);
            let at = CHANGE + frame;
            let most = leaving * landing * x[at].abs();
            assert!(z[at].abs() <= most + CLOSE, "wanted the moved row's two partial passes to bound the level at frame {at}, at most {leaving} times {landing} the input, {most}, got {}", z[at].abs());
        }
        for frame in 0..FADE {
            let ((was_leaving, was_landing), (leaving, landing)) = (passes(frame), passes(frame + 1));
            let bound = leaving * landing * sine + peak * (landing * (leaving - was_leaving).abs() + was_leaving * (landing - was_landing).abs());
            let at = CHANGE + frame;
            let jump = (z[at] - z[at - 1]).abs();
            assert!(jump <= bound + CLOSE, "wanted no jump at frame {at} beyond the sine's steepest {sine} at the two passes' level {}, plus its peak {peak} times their change, {bound}, got {jump}", leaving * landing);
        }
        assert_same_from(z, &placed[channel], CHANGE + FADE, "after the move's fades, the rack as placed from the start");
    }
}

#[test]
fn a_bypassed_row_removed_while_playing_leaves_the_sound_sample_for_sample() {
    let mut with = one(vec![utility(BOOST_DB)]);
    with.tracks[0].rack[EFFECT].set_bypass(true);
    let without = edited(&with, |rack| { rack.remove(EFFECT); });
    assert_untouched(&heard(&with, &[(CHANGE, &without)]), &heard(&with, &[]), "a bypassed Utility removed");
}

#[test]
fn twelve_rows_removed_at_once_all_fade_and_leave_the_rack_without_them() {
    let with = one((0..MANY).map(|_| utility(SMALL_DB)).collect());
    let without = edited(&with, |rack| rack.truncate(EFFECT));
    let (dry, removed) = (heard(&without, &[]), heard(&with, &[(CHANGE, &without)]));
    for channel in 0..2 {
        assert_same_from(&removed[channel], &dry[channel], CHANGE + FADE, "after twelve removed rows' fades, the rack without them");
    }
    assert_no_click(&removed[0], CHANGE, CHANGE + FADE, "twelve +0.6 dB Utility rows removed at once");
}

#[test]
fn an_edit_to_a_silent_tracks_rack_while_playing_leaves_the_song_sample_for_sample() {
    let quiet = track(vec![utility(BOOST_DB), utility(SMALL_DB)], false);
    let project = song(vec![track(vec![utility(BOOST_DB)], true), quiet]);
    let mut gone = project.clone();
    gone.tracks[1].rack.remove(EFFECT);
    let mut moved = project.clone();
    moved.tracks[1].rack.swap(EFFECT, EFFECT + 1);
    let mut cored = project.clone();
    cored.tracks[1].rack.remove(CORE);
    let unedited = heard(&project, &[]);
    assert!(peak_of(&unedited[0]) > 0.0, "wanted the first track heard");
    for (what, edit) in [("a row removed", &gone), ("a row moved", &moved), ("its Core removed", &cored)] {
        assert_untouched(&heard(&project, &[(CHANGE, edit), (CHANGE + TURN, &project)]), &unedited, &format!("the silent track's rack with {what} and undone"));
    }
}

#[test]
fn a_core_removed_while_playing_fades_out_over_960_frames_while_the_other_core_sounds_on() {
    let both = one(vec![Row::Core(core_layer(LEVEL, sine(FIFTH)))]);
    let alone = edited(&both, |rack| { rack.remove(EFFECT); });
    let (pair, single, removed) = (heard(&both, &[]), heard(&alone, &[]), heard(&both, &[(CHANGE, &alone)]));
    for channel in 0..2 {
        assert_until(&removed[channel], &pair[channel], CHANGE, "before the Core's removal");
        assert_crossfade(&removed[channel], &pair[channel], &single[channel], CHANGE, falling, FADE, "the removed Core's fade");
        assert_same_from(&removed[channel], &single[channel], CHANGE + FADE, "after the removed Core's fade, the other Core's note sounding on as if alone from the start");
    }
    assert_no_click(&removed[0], CHANGE, CHANGE + FADE, "a second Core removed");
}

#[test]
fn a_core_removal_undone_inside_its_fade_turns_around_on_the_same_running_synth() {
    let both = one(vec![Row::Core(core_layer(LEVEL, sine(FIFTH)))]);
    let alone = edited(&both, |rack| { rack.remove(EFFECT); });
    let (pair, single, undone) = (heard(&both, &[]), heard(&alone, &[]), heard(&both, &[(CHANGE, &alone), (CHANGE + TURN, &both)]));
    let share = |frame: usize| if frame < TURN { falling(frame) } else { raised(FADE - TURN + frame - TURN + 1) };
    for channel in 0..2 {
        assert_crossfade(&undone[channel], &pair[channel], &single[channel], CHANGE, share, 2 * TURN, "the removed Core's fade turned around by the undo");
        assert_same_from(&undone[channel], &pair[channel], CHANGE + 2 * TURN, "after the undone removal's fade came back up, the same synth with nothing doubled");
    }
    assert_no_click(&undone[0], CHANGE, CHANGE + 2 * TURN, "a second Core removed and its removal undone mid-fade");
}

#[test]
fn a_core_moved_above_another_while_playing_keeps_its_notes_and_crossfades_to_its_new_place() {
    let before = one(vec![utility(BOOST_DB), Row::Core(core_layer(LEVEL, sine(FIFTH)))]);
    let after = edited(&before, |rack| {
        let moved = rack.remove(EFFECT + 1);
        rack.insert(CORE, moved);
    });
    let (first, placed, moved) = (heard(&before, &[]), heard(&after, &[]), heard(&before, &[(CHANGE, &after)]));
    for channel in 0..2 {
        assert_until(&moved[channel], &first[channel], CHANGE, "before the move");
        assert_crossfade(&moved[channel], &first[channel], &placed[channel], CHANGE, falling, FADE, "the moved Core's crossfade from its old place to its new one");
        assert_same_from(&moved[channel], &placed[channel], CHANGE + FADE, "after the move's crossfade, the Core sounding its same note in its new place");
    }
    assert_no_click(&moved[0], CHANGE, CHANGE + FADE, "a Core moved above the other Core and a +6 dB Utility");
}

fn solo_song() -> Project {
    one(vec![utility(BOOST_DB), Row::Core(core_layer(LEVEL, sine(FIFTH)))])
}

const ALONE: CoreSolo = CoreSolo { row: CORE, effects: false };

#[test]
fn a_core_solo_with_effects_off_set_before_play_holds_from_the_first_sample() {
    let project = solo_song();
    let bare = edited(&project, |rack| rack.truncate(EFFECT));
    assert_untouched(&soloed(&project, Some(ALONE), &[]), &heard(&bare, &[]), "the first Core soloed with effects off from before play, against a rack of that Core alone");
}

#[test]
fn a_core_solo_with_effects_off_set_while_playing_fades_over_960_frames_and_settles_as_one_set_before_play() {
    let project = solo_song();
    let (steady, changed) = (soloed(&project, Some(ALONE), &[]), soloed(&project, None, &[(CHANGE, Some(ALONE))]));
    for channel in 0..2 {
        assert_until(&changed[channel], &heard(&project, &[])[channel], CHANGE, "before the solo");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + FADE + BLOCK, "after the solo's fade, the solo as set before play");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + FADE + BLOCK, "the first Core soloed with effects off");
}

#[test]
fn a_core_solo_with_effects_off_lifted_while_playing_fades_back_and_settles_as_one_never_soloed() {
    let project = solo_song();
    let (unsoloed, changed) = (heard(&project, &[]), soloed(&project, Some(ALONE), &[(CHANGE, None)]));
    for channel in 0..2 {
        assert_same_from(&changed[channel], &unsoloed[channel], CHANGE + FADE + BLOCK, "after the solo is lifted and its fade is done, the rack as never soloed");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + FADE + BLOCK, "the first Core's solo with effects off lifted");
}

