use bp::arp::Articulation;
use bp::face::PITCH;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR, VELOCITY};
use bp::theory::{Root, ScaleName};
use support::centre;
use support::roll::{KEYS, Rolled, blocks, corner};

const EMPTY_BEAT: f32 = 3.5;

fn note(pitch: u8, start: f32) -> Note {
    Note { pitch, start, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn song(root: Root, pitches: &[u8]) -> Project {
    let mut project = Project::new();
    project.root = root;
    project.scale = ScaleName::Major;
    let notes = pitches.iter().enumerate().map(|(index, &pitch)| note(pitch, index as f32 * 0.5)).collect();
    project.tracks[0].clips.push(Clip { start: 0, length: TICKS_PER_BAR, label: String::from("line"), notes, file: None });
    project
}

#[test]
fn fold_lists_only_the_pitches_the_clips_notes_use() {
    let mut roll = Rolled::open(&song(Root::C, &[48, 60, 67, 72]));
    assert_eq!(roll.cell("FOLD").map(|(_, on)| on), Some(false), "wanted FOLD in the roll's header, off at first");
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    assert_eq!(roll.session().get("roll_fold"), Some(&Json::Bool(true)), "wanted FOLD remembered with the session");
    assert_eq!(roll.drawn_rows(EMPTY_BEAT), vec![72, 67, 60, 48], "wanted one row for each pitch the clip uses, highest first");
    assert!(!roll.toggle("FOLD"), "wanted FOLD dark after a second press");
    let rows = roll.rows().len();
    assert!(rows > 4, "wanted every pitch's row back with FOLD off, got {rows} rows");
}

#[test]
fn fold_follows_the_clips_edits_as_they_land() {
    let mut roll = Rolled::open(&song(Root::C, &[60, 64, 67]));
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    let (up, _) = roll.cell("+OCT").expect("wanted +OCT in the roll's header");
    roll.press(centre(up));
    assert_eq!(roll.pitches(), vec![72, 76, 79], "wanted +OCT to raise every note an octave");
    let raised = blocks(&roll.fills());
    assert_eq!(raised.len(), 3, "wanted the three raised notes painted on the folded rows, got {raised:?}");
    roll.press(centre(raised[1]));
    roll.key(Key::Delete, false, false);
    assert_eq!(roll.pitches(), vec![72, 79], "wanted the middle row's note deleted");
    assert_eq!(roll.drawn_rows(EMPTY_BEAT), vec![79, 72], "wanted the folded rows to follow the raise and the delete");
}

#[test]
fn an_empty_clip_folds_to_no_rows() {
    let mut roll = Rolled::open(&song(Root::C, &[]));
    assert!(!roll.rows().is_empty(), "wanted rows to draw on before folding");
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    assert_eq!(roll.rows(), Vec::new(), "wanted no rows for a clip without notes");
    let (left, top) = corner(&roll.fills());
    let spot = (left + 3 * KEYS, top + 3 * PITCH);
    roll.press(spot);
    assert_eq!(roll.notes(), Vec::new(), "wanted a press on the empty folded roll to draw nothing");
    assert!(!roll.toggle("FOLD"), "wanted FOLD dark after a second press");
    assert!(!roll.rows().is_empty(), "wanted the rows back with FOLD off");
    roll.press(spot);
    assert_eq!(roll.notes().len(), 1, "wanted the same press to draw a note once the rows are back");
}

#[test]
fn paste_into_a_folded_roll_keeps_its_pitches_and_shows_their_rows() {
    let mut roll = Rolled::open(&song(Root::C, &[60, 67]));
    let high = *blocks(&roll.fills()).first().expect("wanted the notes painted");
    roll.press(centre(high));
    roll.key(Key::Char('c'), false, true);
    roll.key(Key::Delete, false, false);
    assert_eq!(roll.pitches(), vec![60], "wanted the copied G deleted");
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    roll.key(Key::Char('v'), false, true);
    assert_eq!(roll.pitches(), vec![60, 67], "wanted the pasted G kept at its own pitch, not pulled onto a folded row");
    assert_eq!(roll.drawn_rows(EMPTY_BEAT), vec![67, 60], "wanted the pasted pitch's row shown");
}

#[test]
fn paste_with_in_key_and_fold_lands_in_the_key_whatever_the_clip_uses() {
    let mut roll = Rolled::open(&song(Root::D, &[62, 65, 66]));
    roll.key(Key::Char('a'), false, true);
    roll.key(Key::Char('c'), false, true);
    roll.key(Key::Delete, false, false);
    assert_eq!(roll.pitches(), Vec::<u8>::new(), "wanted every copied note deleted");
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    roll.key(Key::Char('v'), false, true);
    assert_eq!(roll.pitches(), vec![62, 64, 66], "wanted D and F sharp pasted where they were and F pulled down onto E, the key's nearest");
}

#[test]
fn fold_with_in_key_lists_the_used_pitches_in_the_key() {
    let mut roll = Rolled::open(&song(Root::D, &[60, 62, 66, 67]));
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    assert_eq!(roll.drawn_rows(EMPTY_BEAT), vec![67, 66, 62], "wanted the used pitches in D major as rows, C left out");
}
