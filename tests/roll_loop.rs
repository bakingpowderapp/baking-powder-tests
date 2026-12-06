use bp::arp::Articulation;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR, VELOCITY};
use support::centre;
use support::roll::{Rolled, blocks};

const CLIP_BEAT: f64 = 8.0;
const HEADER: [&str; 13] = ["BIG", "SAVE", "PREVIEW", "GUIDE", "IN KEY", "FOLD", "FIT", "−OCT", "+OCT", "REV", "/2", "×2", "CHORDS"];

fn note(pitch: u8, start: f32, length: f32) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn song() -> Project {
    let mut project = Project::new();
    let notes = vec![note(60, 1.0, 0.5), note(64, 2.5, 1.25)];
    project.tracks[0].clips.push(Clip { start: 2 * TICKS_PER_BAR, length: TICKS_PER_BAR, label: String::from("line"), notes, file: None });
    project
}

fn looped(roll: &mut Rolled) -> (Option<f64>, Option<f64>, Option<f64>) {
    let session = roll.session();
    let beat = |key: &str| session.get(key).and_then(Json::as_f64);
    (beat("loopStartBeat"), beat("loopEndBeat"), beat("playheadBeat"))
}

fn press_loop(roll: &mut Rolled) {
    let (spot, _) = roll.cell("LOOP").expect("wanted LOOP offered with notes picked");
    roll.press(centre(spot));
}

#[test]
fn loop_is_offered_only_while_notes_are_picked() {
    let mut roll = Rolled::open(&song());
    let missing = |roll: &mut Rolled| HEADER.into_iter().filter(|label| roll.cell(label).is_none()).collect::<Vec<&str>>();
    assert_eq!(roll.cell("LOOP"), None, "wanted no LOOP with no notes picked");
    assert_eq!(missing(&mut roll), Vec::<&str>::new(), "wanted the rest of the header shown without LOOP");
    roll.key(Key::Char('a'), false, true);
    assert_eq!(roll.cell("LOOP").map(|(_, on)| on), Some(false), "wanted LOOP offered once notes are picked");
    assert_eq!(missing(&mut roll), Vec::<&str>::new(), "wanted the rest of the header kept beside LOOP");
    roll.key(Key::Escape, false, false);
    assert_eq!(roll.cell("LOOP"), None, "wanted LOOP gone once the notes are let go");
}

#[test]
fn loop_spans_the_picked_notes_in_song_time() {
    let mut roll = Rolled::open(&song());
    assert_eq!(looped(&mut roll), (None, None, Some(CLIP_BEAT)), "wanted no loop before LOOP, play starting at the clip pressed");
    let before = roll.notes();
    roll.key(Key::Char('a'), false, true);
    press_loop(&mut roll);
    assert_eq!(looped(&mut roll), (Some(CLIP_BEAT + 1.0), Some(CLIP_BEAT + 3.75), Some(CLIP_BEAT + 1.0)), "wanted the loop from the first note's start to the last note's end, beats 9 to 11.75, play starting at the loop");
    assert_eq!(roll.notes(), before, "wanted LOOP to leave the notes alone");
}

#[test]
fn loop_follows_the_note_picked() {
    let mut roll = Rolled::open(&song());
    let painted = blocks(&roll.fills());
    let [high, low] = painted[..] else {
        panic!("wanted the two notes painted, got {painted:?}");
    };
    roll.press(centre(low));
    press_loop(&mut roll);
    assert_eq!(looped(&mut roll), (Some(CLIP_BEAT + 1.0), Some(CLIP_BEAT + 1.5), Some(CLIP_BEAT + 1.0)), "wanted the loop over the low note alone");
    roll.press(centre(high));
    press_loop(&mut roll);
    assert_eq!(looped(&mut roll), (Some(CLIP_BEAT + 2.5), Some(CLIP_BEAT + 3.75), Some(CLIP_BEAT + 2.5)), "wanted the loop moved over the high note alone");
}

#[test]
fn undo_and_redo_take_the_loop_and_play_start_back_and_forth_over_a_loop_press() {
    let mut roll = Rolled::open(&song());
    roll.key(Key::Char('a'), false, true);
    press_loop(&mut roll);
    let looped_over = (Some(CLIP_BEAT + 1.0), Some(CLIP_BEAT + 3.75), Some(CLIP_BEAT + 1.0));
    assert_eq!(looped(&mut roll), looped_over, "wanted LOOP to loop over the picked notes");
    roll.key(Key::Char('z'), false, true);
    assert_eq!(looped(&mut roll), (None, None, Some(CLIP_BEAT)), "wanted undo to drop the loop and put play back at the clip pressed");
    roll.key(Key::Char('z'), true, true);
    assert_eq!(looped(&mut roll), looped_over, "wanted redo to bring the loop and its play start back");
}
