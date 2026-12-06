use bp::keyboard::Key;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR};
use support::roll::Rolled;

const EMPTY_BEAT: f32 = 1.5;
const OTHERS: [&str; 12] = ["BIG", "SAVE", "PREVIEW", "GUIDE", "IN KEY", "FOLD", "−OCT", "+OCT", "REV", "/2", "×2", "CHORDS"];

fn song(notes: Vec<Note>) -> Project {
    let mut project = Project::new();
    project.tracks[0].clips.push(Clip { start: 0, length: TICKS_PER_BAR, label: String::from("line"), notes, file: None });
    project
}

fn missing(roll: &mut Rolled) -> Vec<&'static str> {
    OTHERS.into_iter().filter(|label| roll.cell(label).is_none()).collect()
}

#[test]
fn fit_is_hidden_on_an_empty_clip_and_offered_once_it_holds_a_note() {
    let mut roll = Rolled::open(&song(Vec::new()));
    assert_eq!(roll.cell("FIT"), None, "wanted no FIT on a clip with no notes");
    assert_eq!(missing(&mut roll), Vec::<&str>::new(), "wanted the rest of the header shown without FIT");
    let row = roll.rows()[0];
    roll.draw(row, EMPTY_BEAT).expect("wanted a press on the empty roll to draw a note");
    assert_eq!(roll.cell("FIT").map(|(_, on)| on), Some(false), "wanted FIT offered once the clip holds a note");
    assert_eq!(missing(&mut roll), Vec::<&str>::new(), "wanted the rest of the header kept beside FIT");
    roll.key(Key::Char('z'), false, true);
    assert_eq!(roll.notes(), Vec::new(), "wanted undo to take the drawn note back");
    assert_eq!(roll.cell("FIT"), None, "wanted FIT gone again once the clip is empty");
}
