use bp::app::{App, Event, Request};
use bp::arp::Articulation;
use bp::json;
use bp::project::{Clip, Note, Project, TICKS_PER_BAR, TICKS_PER_BEAT, VELOCITY, beats};
use support::roll::cell;
use support::{centre, clip_block, painted};

const TIMES_TWO: &str = "×2";
const OVER_TWO: &str = "/2";
const ONE_BAR: i32 = TICKS_PER_BAR;
const TWO_BARS: i32 = 2 * TICKS_PER_BAR;
const THREE_BARS: i32 = 3 * TICKS_PER_BAR;
const TICK: i32 = 1;
const HALVINGS_TO_A_BEAT: usize = 3;
const HALVINGS_TO_A_TICK: usize = 13;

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
    let (spot, _) = cell(&painted(app), label).unwrap_or_else(|| panic!("wanted {label} in the roll's header"));
    click(app, centre(spot));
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
fn times_two_stops_at_the_next_clip_and_cuts_the_notes_there() {
    let mut app = open(vec![clip(0, TWO_BARS, phrase()), clip(THREE_BARS, ONE_BAR, vec![note(72, 0.0, 4.0)])]);
    let project = press(&mut app, TIMES_TWO).expect("wanted ×2 to change the clip with a clip in the way");
    assert_eq!(laid(&project, 0), (THREE_BARS, vec![(0.0, 4.0), (4.0, 4.0), (8.0, 4.0)]), "wanted ×2 to stretch the notes and end the clip at bar four where the next begins, the last note cut there, got {:?}", laid(&project, 0));
    assert_eq!(laid(&project, 1), (ONE_BAR, vec![(0.0, 4.0)]), "wanted the clip in the way left as it was, got {:?}", laid(&project, 1));
    let hemmed = press(&mut app, TIMES_TWO).expect("wanted ×2 to act on a clip already touching the next");
    assert_eq!(laid(&hemmed, 0), (THREE_BARS, vec![(0.0, 8.0), (8.0, 4.0)]), "wanted ×2 with no room left to keep the clip's end and the notes that still start inside it, cut at the end, got {:?}", laid(&hemmed, 0));
}

#[test]
fn over_two_halves_below_a_beat_down_to_one_tick() {
    let mut app = open(vec![clip(0, TWO_BARS, vec![note(60, 0.0, 8.0)])]);
    let mut last = None;
    for _ in 0..HALVINGS_TO_A_BEAT {
        last = press(&mut app, OVER_TWO);
    }
    let beat = last.take().expect("wanted the first halvings to change the clip");
    assert_eq!(laid(&beat, 0), (TICKS_PER_BEAT, vec![(0.0, 1.0)]), "wanted three halvings to leave a one-beat clip holding a one-beat note, got {:?}", laid(&beat, 0));
    let half = press(&mut app, OVER_TWO).expect("wanted /2 to halve a one-beat clip");
    assert_eq!(laid(&half, 0), (TICKS_PER_BEAT / 2, vec![(0.0, 0.5)]), "wanted /2 to take a one-beat clip to half a beat, got {:?}", laid(&half, 0));
    for _ in HALVINGS_TO_A_BEAT + 1..HALVINGS_TO_A_TICK + 2 {
        last = press(&mut app, OVER_TWO).or(last);
    }
    let least = last.expect("wanted the halvings below a beat to change the clip");
    let tick = beats(TICK) as f32;
    assert_eq!(laid(&least, 0), (TICK, vec![(0.0, tick)]), "wanted halving to stop at a one-tick clip holding a one-tick note, got {:?}", laid(&least, 0));
}
