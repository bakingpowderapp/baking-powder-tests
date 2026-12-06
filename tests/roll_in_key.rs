use bp::arp::Articulation;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR, VELOCITY};
use bp::theory::{Root, ScaleName};
use support::centre;
use support::roll::{Rolled, blocks};
use support::sent_notes;

const D_MAJOR: [u8; 7] = [2, 4, 6, 7, 9, 11, 1];
const EMPTY_BEAT: f32 = 3.5;
const OTHER_EMPTY_BEAT: f32 = 2.5;
const LEAST_ROWS: usize = 7;

fn note(pitch: u8, start: f32) -> Note {
    Note { pitch, start, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn in_d(pitch: u8) -> bool {
    D_MAJOR.contains(&(pitch % 12))
}

fn in_d_major(pitches: &[u8]) -> Project {
    let mut project = Project::new();
    project.root = Root::D;
    project.scale = ScaleName::Major;
    let notes = pitches.iter().enumerate().map(|(index, &pitch)| note(pitch, index as f32 * 0.5)).collect();
    project.tracks[0].clips.push(Clip { start: 0, length: TICKS_PER_BAR, label: String::from("line"), notes, file: None });
    project
}

fn next_below(pitches: &[u8], kept: impl Fn(u8) -> bool) -> bool {
    pitches.windows(2).all(|pair| pair[1] < pair[0] && (pair[1] + 1..pair[0]).all(|between| !kept(between)))
}

#[test]
fn in_key_lists_only_the_song_keys_rows_and_draws_only_on_them() {
    let mut roll = Rolled::open(&in_d_major(&[62]));
    assert_eq!(roll.cell("IN KEY").map(|(_, on)| on), Some(false), "wanted IN KEY in the roll's header, off at first");
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    assert_eq!(roll.session().get("roll_in_key"), Some(&Json::Bool(true)), "wanted IN KEY remembered with the session");
    let keyed = roll.drawn_rows(EMPTY_BEAT);
    assert!(keyed.len() >= LEAST_ROWS, "wanted at least an octave of rows to draw on, got {keyed:?}");
    assert!(keyed.iter().all(|&pitch| in_d(pitch)), "wanted every row drawn on to be in D major, got {keyed:?}");
    assert!(next_below(&keyed, in_d), "wanted each row the next D major pitch below the row above, got {keyed:?}");
    assert!(!roll.toggle("IN KEY"), "wanted IN KEY dark after a second press");
    let plain = roll.drawn_rows(OTHER_EMPTY_BEAT);
    assert!(plain.iter().any(|&pitch| !in_d(pitch)), "wanted rows outside the key back with IN KEY off, got {plain:?}");
    assert!(next_below(&plain, |_| true), "wanted every semitone a row again with IN KEY off, got {plain:?}");
}

#[test]
fn hidden_notes_keep_sounding_and_drop_out_of_the_selection() {
    let mut roll = Rolled::open(&in_d_major(&[60, 62, 65, 66]));
    assert_eq!(blocks(&roll.fills()).len(), 4, "wanted all four notes painted with IN KEY off");
    roll.key(Key::Char('a'), false, true);
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    assert_eq!(blocks(&roll.fills()).len(), 2, "wanted only the two notes in D major painted with IN KEY on");
    roll.key(Key::Delete, false, false);
    assert_eq!(roll.pitches(), vec![60, 65], "wanted Delete to take only the shown notes, the hidden ones dropped from the selection");
    let sounding: Vec<u8> = sent_notes(&roll.project(), 0, 0).iter().map(|sent| sent.pitch).collect();
    assert_eq!(sounding, vec![60, 65], "wanted the hidden notes still sent to the synth");
    roll.key(Key::Char('a'), false, true);
    assert_eq!(roll.cell("LOOP"), None, "wanted select all to pick none of the hidden notes, leaving LOOP unoffered");
}

#[test]
fn paste_lands_on_the_nearest_pitch_in_key_rounding_down_on_ties() {
    let mut roll = Rolled::open(&in_d_major(&[60, 65, 70]));
    roll.key(Key::Char('a'), false, true);
    roll.key(Key::Char('c'), false, true);
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    roll.key(Key::Char('v'), false, true);
    let mut landed: Vec<(u8, f32)> = roll.notes().iter().map(|note| (note.pitch, note.start)).collect();
    landed.sort_by_key(|&(pitch, _)| pitch);
    assert_eq!(landed, vec![(59, 0.0), (60, 0.0), (64, 0.5), (65, 0.5), (69, 1.0), (70, 1.0)], "wanted C, F and B flat pasted a semitone down onto B, E and A beside the hidden originals");
}

#[test]
fn moving_a_note_steps_through_the_keys_rows() {
    let mut roll = Rolled::open(&in_d_major(&[62]));
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    let fills = roll.fills();
    let (&block, band) = (blocks(&fills).first().expect("wanted the note painted"), support::roll::rows(&fills)[0]);
    let grabbed = centre(block);
    roll.drag(grabbed, (grabbed.0, grabbed.1 - band.h));
    assert_eq!(roll.pitches(), vec![64], "wanted a one-row drag up to land D on E");
    let mut stepped = Vec::new();
    for (key, shift) in [(Key::Up, false), (Key::Down, true), (Key::Down, false)] {
        roll.key(key, shift, false);
        stepped.extend(roll.pitches());
    }
    assert_eq!(stepped, vec![66, 54, 52], "wanted up to reach F sharp, shift down an octave below it, then down a row to E");
}
