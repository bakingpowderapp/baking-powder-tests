use bp::arp::{Arp, Articulation, MidiRow};
use bp::audio::{Audio, Renderer};
use bp::fx::params::{Delay, DelayMode};
use bp::fx::{Kind, Params, Slot};
use bp::project::{Aim, Clip, Host, LaneLfo, LfoShape, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use support::{AUDIBLE, BLOCK, FRAMES_PER_BEAT, LEVEL, SAMPLE_RATE, beat_frame, channels_apart, core, effect, midi, peak_of};

const CLIP_BEATS: i32 = 8;
const ECHO_MS: f64 = 2000.0;
const BLIP_BEATS: f32 = 0.25;
const HELD_BEATS: f32 = 6.0;
const PARALLEL_ROW: usize = 2;
const CHANGED_AT: usize = 1;
const FIRST_ECHO: usize = 4;
const FIRST_ECHO_GONE: usize = 6;
const UNDONE_AT: usize = 7;
const SECOND_ECHO: usize = 8;
const HEARD_UNTIL: usize = 10;
const LAGGED_ROW: usize = 2;
const SWAY_HZ: f64 = 3.0;
const LAG_MS: f64 = 120.0;
const CORE_ROW: usize = 1;
const FIFTH: i8 = 7;

fn echo() -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, feedback: 0.0, dry: 0.0, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn bypassed(mut row: Row) -> Row {
    row.set_bypass(true);
    row
}

fn song(rack: Vec<Row>, beats: f32) -> Project {
    let note = Note { pitch: 60, start: 0.0, length: beats, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let clip = Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None };
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(0, Track { name: String::from("A"), rack, clips: vec![clip], ..Track::blank() });
    project.identify();
    project.seed();
    project
}

fn render_to(renderer: &mut Renderer, heard: &mut [Vec<f32>; 2], frame: usize) {
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    while heard[0].len() < frame {
        let n = BLOCK.min(frame - heard[0].len());
        renderer.render(&mut l[..n], &mut r[..n]);
        heard[0].extend_from_slice(&l[..n]);
        heard[1].extend_from_slice(&r[..n]);
    }
}

fn played(song: &Project, edits: &[(usize, Project)]) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    audio.sync(song, None, &[], &[]);
    audio.play(0.0);
    let mut heard = [Vec::new(), Vec::new()];
    for (beat, edited) in edits {
        render_to(&mut renderer, &mut heard, beat_frame(*beat));
        audio.sync(edited, None, &[], &[]);
    }
    render_to(&mut renderer, &mut heard, beat_frame(HEARD_UNTIL));
    heard
}

fn swayed(row: usize, phase: f64) -> LaneLfo {
    LaneLfo { amount: 0.5, shape: LfoShape::Square, sync: false, rate_hz: SWAY_HZ, phase, lag_ms: LAG_MS, ..LaneLfo::blank(Aim::knob(row, "STRIP", "GAIN")) }
}

fn beat_of(frame: Option<usize>) -> Option<f64> {
    frame.map(|frame| frame as f64 / FRAMES_PER_BEAT)
}

#[test]
fn removing_the_second_of_two_delays_in_a_band_keeps_the_first_ones_echoes() {
    let mut parallel = effect(Kind::Parallel);
    parallel.set_chains([2, 0, 0, 0]);
    let before = song(vec![midi(Arp::DEFAULT), core(LEVEL), parallel, echo(), bypassed(echo())], BLIP_BEATS);
    let mut removed = before.clone();
    let rack = &mut removed.tracks[0].rack;
    rack.remove(PARALLEL_ROW + 2);
    rack[PARALLEL_ROW].set_chains([1, 0, 0, 0]);
    let untouched = played(&before, &[]);
    let echoed = peak_of(&untouched[0][beat_frame(FIRST_ECHO)..beat_frame(FIRST_ECHO + 1)]);
    assert!(echoed > AUDIBLE, "wanted the first delay's echo heard at beat {FIRST_ECHO}, got a peak of {echoed}");
    let edited = played(&before, &[(CHANGED_AT, removed)]);
    let [left, right] = channels_apart(&edited, &untouched);
    assert!(left.is_none() && right.is_none(), "wanted the first delay's echo heard on through the bypassed second delay's removal at beat {CHANGED_AT}, as when nothing is removed, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
}

#[test]
fn dragging_an_effect_above_or_below_a_core_keeps_the_cores_held_note_sounding() {
    for (rack, way) in [(vec![midi(Arp::DEFAULT), core(LEVEL), bypassed(echo())], "above"), (vec![midi(Arp::DEFAULT), bypassed(echo()), core(LEVEL)], "below")] {
        let before = song(rack, HELD_BEATS);
        let mut dragged = before.clone();
        dragged.tracks[0].rack.swap(1, 2);
        let untouched = played(&before, &[]);
        let held = peak_of(&untouched[0][beat_frame(CHANGED_AT + 1)..beat_frame(CHANGED_AT + 2)]);
        assert!(held > AUDIBLE, "wanted the held note sounding after beat {CHANGED_AT}, got a peak of {held}");
        let edited = played(&before, &[(CHANGED_AT, dragged)]);
        let [left, right] = channels_apart(&edited, &untouched);
        assert!(left.is_none() && right.is_none(), "wanted the Core's held note to sound on through the bypassed delay dragged {way} it at beat {CHANGED_AT}, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
    }
}

#[test]
fn removing_the_first_of_two_like_delays_and_undoing_leaves_the_second_its_echo() {
    let before = song(vec![midi(Arp::DEFAULT), core(LEVEL), echo(), echo()], BLIP_BEATS);
    let mut removed = before.clone();
    removed.tracks[0].rack.remove(2);
    let untouched = played(&before, &[]);
    let second = peak_of(&untouched[0][beat_frame(SECOND_ECHO)..beat_frame(SECOND_ECHO + 1)]);
    assert!(second > AUDIBLE, "wanted the echo of the echo heard at beat {SECOND_ECHO}, got a peak of {second}");
    let edited = played(&before, &[(FIRST_ECHO_GONE, removed), (UNDONE_AT, before.clone())]);
    let [left, right] = channels_apart(&edited, &untouched);
    assert!(left.is_none() && right.is_none(), "wanted the second delay to keep the echo it holds through the first delay's removal at beat {FIRST_ECHO_GONE} and its undo, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
}

#[test]
fn a_lagged_lfo_keeps_its_own_smoothing_when_its_row_moves() {
    let rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Utility), bypassed(effect(Kind::Utility))];
    for (lanes, said) in [(vec![swayed(LAGGED_ROW, 0.0)], "past a row with no lane"), (vec![swayed(LAGGED_ROW, 0.0), swayed(LAGGED_ROW + 1, 0.5)], "past a row whose own lane sways the other way")] {
        let mut before = song(rack.clone(), HELD_BEATS);
        before.tracks[0].automation.lfos = lanes;
        let mut moved = before.clone();
        moved.move_row(Host::Track(0), LAGGED_ROW, LAGGED_ROW + 1);
        assert!(moved.tracks[0].rack[LAGGED_ROW].bypassed() && moved.tracks[0].automation.lfos[0].aim == Aim::knob(LAGGED_ROW + 1, "STRIP", "GAIN"), "wanted the swaying Utility and its lane moved down a row");
        let untouched = played(&before, &[]);
        let edited = played(&before, &[(CHANGED_AT, moved)]);
        let [left, right] = channels_apart(&edited, &untouched);
        assert!(left.is_none() && right.is_none(), "wanted the Utility's lagged LFO to sway on as it does untouched when its row moves {said} at beat {CHANGED_AT}, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
    }
}

fn pasted_under(before: &Project, row: usize, like: bool) -> Project {
    let mut pasted = before.clone();
    let mut copy = pasted.tracks[0].rack[row];
    match &mut copy {
        Row::Midi(midi) if !like => midi.transpose = -FIFTH,
        Row::Core(layer) if !like => layer.level = LEVEL / 2.0,
        _ => {}
    }
    pasted.insert_rows(Host::Track(0), row + 1, vec![copy]);
    assert!(!pasted.tracks[0].rack[row + 1].id().same(pasted.tracks[0].rack[row].id()), "wanted the pasted row given an id of its own");
    pasted
}

#[test]
fn only_a_times_copy_continues_the_row_above_and_a_row_pasted_under_its_like_is_a_new_row() {
    let rows = [(vec![midi(Arp::DEFAULT), core(LEVEL)], CORE_ROW, "Core"), (vec![Row::Midi(MidiRow { transpose: FIFTH, ..MidiRow::DEFAULT }), core(LEVEL)], 0, "MIDI row")];
    for (rack, row, kind) in rows {
        let before = song(rack, HELD_BEATS);
        let untouched = played(&before, &[]);
        let mut stepped = before.clone();
        stepped.tracks[0].rack[row].set_times(2);
        let copied = played(&before, &[(CHANGED_AT, stepped)]);
        let [left, right] = channels_apart(&copied, &untouched);
        assert!(left.is_none() && right.is_none(), "wanted the held note to sound on as untouched when the {kind}'s times is stepped to 2 at beat {CHANGED_AT}, its copy continuing the row above, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
        let like = played(&before, &[(CHANGED_AT, pasted_under(&before, row, true))]);
        let unlike = played(&before, &[(CHANGED_AT, pasted_under(&before, row, false))]);
        let [left, right] = channels_apart(&like, &unlike);
        assert!(left.is_none() && right.is_none(), "wanted a {kind} pasted under its like at beat {CHANGED_AT} taken as the new row it is, as one pasted with other settings is, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
    }
}
