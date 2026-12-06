use bp::app::{App, Event, Request};
use bp::arp::Articulation;
use bp::json;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR, TICKS_PER_BEAT, VELOCITY};
use support::{centre, clip_block, painted, word_cell};

const TIMES_TWO: &str = "×2";
const OVER_TWO: &str = "/2";
const ONE_BAR: i32 = TICKS_PER_BAR;
const TWO_BARS: i32 = 2 * TICKS_PER_BAR;

fn note(pitch: u8, start: f32, length: f32) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn phrase() -> Vec<Note> {
    vec![note(60, 0.0, 2.0), note(64, 2.0, 2.0), note(67, 4.0, 4.0)]
}

fn clip(start: i32, length: i32, notes: Vec<Note>) -> Clip {
    Clip { start, length, label: String::from("phrase"), notes, file: None }
}

fn open(clips: Vec<Clip>) -> App {
    let mut project = Project::new();
    project.tracks[0].clips = clips;
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"snap\":\"1/4\"}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    let block = clip_block(&painted(&mut app));
    click(&mut app, centre(block));
    app.take_requests();
    app
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
}

fn remembered(app: &mut App) -> Option<Project> {
    let text = app.take_requests().into_iter().rev().find_map(|request| if let Request::Remember { json } = request { Some(json) } else { None })?;
    let session = json::parse(&text).expect("wanted the remembered session to parse");
    Some(Project::from_json(session.get("project").expect("wanted the remembered session to hold the project")).expect("wanted the remembered project to read"))
}

fn press(app: &mut App, label: &str) -> Option<Project> {
    let cell = word_cell(&painted(app), label);
    click(app, centre(cell));
    remembered(app)
}

fn laid(project: &Project, index: usize) -> (i32, Vec<(f32, f32)>) {
    let clip = &project.tracks[0].clips[index];
    (clip.length, clip.notes.iter().map(|note| (note.start, note.length)).collect())
}

#[test]
fn times_two_doubles_every_note_and_the_clip_with_them() {
    let mut app = open(vec![clip(0, TWO_BARS, phrase())]);
    let project = press(&mut app, TIMES_TWO).expect("wanted ×2 to change the clip");
    assert_eq!(laid(&project, 0), (2 * TWO_BARS, vec![(0.0, 4.0), (4.0, 4.0), (8.0, 8.0)]), "wanted ×2 to double each note's start and length and the clip to four bars, got {:?}", laid(&project, 0));
}

#[test]
fn over_two_halves_them_and_times_two_brings_them_back() {
    let mut app = open(vec![clip(0, TWO_BARS, phrase())]);
    let halved = press(&mut app, OVER_TWO).expect("wanted /2 to change the clip");
    assert_eq!(laid(&halved, 0), (ONE_BAR, vec![(0.0, 1.0), (1.0, 1.0), (2.0, 2.0)]), "wanted /2 to halve each note and the clip to one bar, got {:?}", laid(&halved, 0));
    let back = press(&mut app, TIMES_TWO).expect("wanted ×2 to change the clip");
    assert_eq!(laid(&back, 0), (TWO_BARS, vec![(0.0, 2.0), (2.0, 2.0), (4.0, 4.0)]), "wanted ×2 after /2 to bring the phrase back as it was, got {:?}", laid(&back, 0));
}

#[test]
fn times_two_does_nothing_where_a_following_clip_is_in_the_way() {
    let mut app = open(vec![clip(0, TWO_BARS, phrase()), clip(TWO_BARS, ONE_BAR, vec![note(72, 0.0, 4.0)])]);
    assert!(press(&mut app, TIMES_TWO).is_none(), "wanted ×2 to change nothing with a clip in the way of the doubled length");
}

#[test]
fn over_two_stops_short_of_a_beat() {
    let mut app = open(vec![clip(0, TWO_BARS, vec![note(60, 0.0, 8.0)])]);
    press(&mut app, OVER_TWO).expect("wanted the first /2 to change the clip");
    press(&mut app, OVER_TWO).expect("wanted the second /2 to change the clip");
    let beat = press(&mut app, OVER_TWO).expect("wanted the third /2 to change the clip");
    assert_eq!(laid(&beat, 0), (TICKS_PER_BEAT, vec![(0.0, 1.0)]), "wanted three halvings to leave a one-beat clip holding a one-beat note, got {:?}", laid(&beat, 0));
    assert!(press(&mut app, OVER_TWO).is_none(), "wanted a fourth /2 to leave the one-beat clip alone");
}
