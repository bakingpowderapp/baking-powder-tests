use bp::arp::Articulation;
use bp::keyboard::Key;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR, VELOCITY};
use bp::theory::{Root, ScaleName};
use support::centre;
use support::roll::{Rolled, blocks, labels, name, rows};

const EMPTY_BEAT: f32 = 3.5;
const D: u8 = 2;
const B_FLAT: u8 = 10;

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

fn names(found: &[(String, i32)]) -> Vec<String> {
    found.iter().map(|(label, _)| label.clone()).collect()
}

#[test]
fn in_key_labels_each_octave_on_the_root_row() {
    let mut roll = Rolled::open(&song(Root::D, &[62]));
    let plain = names(&labels(&roll.fills()));
    assert!(!plain.is_empty() && plain.iter().all(|label| label.starts_with('C') && !label.contains('\u{266D}')), "wanted IN KEY off to label the C rows, got {plain:?}");
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    let fills = roll.fills();
    let keyed = labels(&fills);
    assert!(keyed.len() >= 2, "wanted at least two octaves labelled with IN KEY on, got {keyed:?}");
    let bands = rows(&fills);
    for (label, y) in keyed {
        let band = bands.iter().copied().find(|band| band.y <= y && y < band.y + band.h).unwrap_or_else(|| panic!("wanted {label} beside a row"));
        let pitch = roll.draw(band, EMPTY_BEAT).unwrap_or_else(|| panic!("wanted the row labelled {label} to draw a note"));
        assert_eq!((pitch % 12, name(pitch)), (D, label.clone()), "wanted {label} on its own D row, the song key's root");
    }
}

#[test]
fn a_flat_root_labels_its_rows_spelled_flat() {
    let mut roll = Rolled::open(&song(Root::Bb, &[70]));
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    let keyed = names(&labels(&roll.fills()));
    let wanted: Vec<String> = keyed.iter().map(|label| label.chars().filter(char::is_ascii_digit).collect::<String>()).filter_map(|octave| octave.parse::<u8>().ok()).map(|octave| name((octave + 1) * 12 + B_FLAT)).collect();
    assert!(!keyed.is_empty() && keyed == wanted, "wanted every label a B flat octave, got {keyed:?}");
}

#[test]
fn fold_hiding_the_root_row_leaves_no_label() {
    let mut roll = Rolled::open(&song(Root::D, &[62, 64, 66, 69]));
    assert!(roll.toggle("IN KEY"), "wanted IN KEY lit after its press");
    assert!(roll.toggle("FOLD"), "wanted FOLD lit after its press");
    assert_eq!(names(&labels(&roll.fills())), vec![String::from("D4")], "wanted the used D row labelled alone");
    let lowest = *blocks(&roll.fills()).last().expect("wanted the notes painted");
    roll.press(centre(lowest));
    roll.key(Key::Delete, false, false);
    assert_eq!(roll.pitches(), vec![64, 66, 69], "wanted the D deleted");
    assert_eq!(labels(&roll.fills()), Vec::new(), "wanted no label once FOLD hides the root row");
}
