use bp::app::{App, Event, Request};
use bp::arp::Articulation;
use bp::json;
use bp::project::{Clip, Note, Project, TICKS_PER_BEAT, VELOCITY};
use support::{centre, clip_block, painted, word_cell};

const OCTAVE: u8 = 12;
const TRIAD: [u8; 3] = [60, 64, 67];
const TOP: u8 = 107;
const LOW: u8 = 12;
const UP: &str = "+OCT";
const DOWN: &str = "−OCT";

fn note(pitch: u8, start: f32) -> Note {
    Note { pitch, start, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn open(pitches: &[u8]) -> App {
    let mut project = Project::new();
    let notes = pitches.iter().enumerate().map(|(index, &pitch)| note(pitch, index as f32)).collect();
    project.tracks[0].clips.push(Clip { start: 0, length: 4 * TICKS_PER_BEAT, label: String::from("line"), notes, file: None });
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", project.to_json().write());
    let mut app = App::new();
    app.resume(&session);
    let clip = clip_block(&painted(&mut app));
    click(&mut app, centre(clip));
    app
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
}

fn press(app: &mut App, label: &str) {
    let cell = word_cell(&painted(app), label);
    click(app, centre(cell));
}

fn pitches(app: &mut App) -> Vec<u8> {
    let text = app.take_requests().into_iter().rev().find_map(|request| if let Request::Remember { json } = request { Some(json) } else { None }).expect("wanted the session remembered after the press");
    let session = json::parse(&text).expect("wanted the remembered session to parse");
    let project = Project::from_json(session.get("project").expect("wanted the remembered session to hold the project")).expect("wanted the remembered project to read");
    project.tracks[0].clips[0].notes.iter().map(|note| note.pitch).collect()
}

#[test]
fn the_octave_cells_move_every_note_of_the_clip_an_octave() {
    let mut app = open(&TRIAD);
    press(&mut app, UP);
    let raised = pitches(&mut app);
    assert_eq!(raised, TRIAD.map(|pitch| pitch + OCTAVE).to_vec(), "wanted every note an octave up after +OCT, got {raised:?}");
    press(&mut app, DOWN);
    press(&mut app, DOWN);
    let lowered = pitches(&mut app);
    assert_eq!(lowered, TRIAD.map(|pitch| pitch - OCTAVE).to_vec(), "wanted every note an octave below where it began after two −OCT presses, got {lowered:?}");
}

#[test]
fn a_note_at_the_edge_of_the_roll_keeps_the_clip_where_it_is() {
    let mut app = open(&[TOP - OCTAVE - 1, TOP]);
    press(&mut app, UP);
    let kept = pitches(&mut app);
    assert_eq!(kept, vec![TOP - OCTAVE - 1, TOP], "wanted +OCT refused with a note already at the top key, got {kept:?}");
    let mut app = open(&[LOW, LOW + OCTAVE + 1]);
    press(&mut app, DOWN);
    let kept = pitches(&mut app);
    assert_eq!(kept, vec![LOW, LOW + OCTAVE + 1], "wanted −OCT refused with a note already at the bottom key, got {kept:?}");
}
