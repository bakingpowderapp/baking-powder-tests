use bp::app::{App, Event};
use bp::audio::Renderer;
use bp::draw::{Fill, Rect, Tone};
use bp::json::{self, Json};
use bp::keyboard::{DEFAULT_OCTAVE, Key, pitch};
use bp::project::{Project, Track};
use support::{BLOCK, SAMPLE_RATE, WIDTH, beat_frame, call, centre};

const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const PITCH: i32 = TILE - BORDER;
const TALL: i32 = 1200;
const STEP: usize = 2;
const RECORD_BUTTON: usize = 3;
const FIRST: usize = 0;
const SECOND: usize = 1;
const ON_FIRST: char = 'a';
const ON_SECOND: char = 'g';

fn opened() -> (App, Renderer) {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, name) in ["A", "B"].iter().enumerate() {
        project.add_track_outside(at, Track { name: String::from(*name), ..Track::blank() });
    }
    let text = format!("{{\"project\":{},\"keyboard\":true,\"palette\":false,\"selected\":{FIRST}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    let renderer = app.audio_started(SAMPLE_RATE, BLOCK, BLOCK as u32);
    app.draw(WIDTH, TALL);
    app.take_requests();
    (app, renderer)
}

fn rail_wash(fills: &[Fill]) -> Option<Rect> {
    fills.iter().find(|fill| fill.tone == Tone::Ink25 && fill.rect.y < RAIL && fill.rect.h >= 30).map(|fill| fill.rect)
}

fn record_button(app: &mut App) -> Rect {
    let mut found: Vec<Rect> = Vec::new();
    for x in (0..WIDTH).step_by(STEP) {
        app.event(Event::Move { x, y: RAIL / 2 });
        if let Some(rect) = rail_wash(app.draw(WIDTH, TALL))
            && found.last() != Some(&rect)
        {
            found.push(rect);
        }
        if let Some(record) = found.get(RECORD_BUTTON) {
            return *record;
        }
    }
    panic!("wanted Record as the fourth button across the header, found {found:?}");
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.draw(WIDTH, TALL);
}

fn tile(slot: usize) -> (i32, i32) {
    (TILE / 2, RAIL + slot as i32 * PITCH + 2 * BORDER)
}

fn advance(app: &mut App, renderer: &mut Renderer, frames: usize) {
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let mut done = 0;
    while done < frames {
        let n = BLOCK.min(frames - done);
        renderer.render(&mut l[..n], &mut r[..n]);
        done += n;
        app.tick(n as f32 / SAMPLE_RATE as f32);
    }
}

fn played(app: &mut App, renderer: &mut Renderer, key: char) {
    app.event(Event::Key { key: Key::Char(key), shift: false, command: false, repeat: false });
    advance(app, renderer, beat_frame(1));
    app.event(Event::KeyUp { key: Key::Char(key) });
    advance(app, renderer, beat_frame(1));
}

fn struck(key: char) -> i64 {
    i64::from(pitch(key, DEFAULT_OCTAVE).unwrap_or_else(|| panic!("wanted {key} to play a note")))
}

fn pitches(app: &mut App, track: usize) -> Vec<i64> {
    let args = format!(r#"{{"path":"tracks/{track}/clips","notes":true}}"#);
    let reply = call(app, "read", &args);
    assert!(!reply.failed, "wanted read {args} answered, got {}", reply.text);
    let clips = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted read {args} to answer JSON, got {}", reply.text));
    let notes = clips.as_array().unwrap_or(&[]).iter().flat_map(|clip| clip.get("notes").and_then(Json::as_array).unwrap_or(&[]).to_vec());
    notes.filter_map(|note| note.get("pitch").or_else(|| note.as_array().and_then(<[Json]>::first)).and_then(Json::as_i64)).collect()
}

#[test]
fn a_take_started_on_one_track_lands_its_notes_there_and_ends_when_another_track_is_selected() {
    let (mut app, mut renderer) = opened();
    let record = record_button(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, beat_frame(1));
    played(&mut app, &mut renderer, ON_FIRST);
    click(&mut app, tile(SECOND));
    played(&mut app, &mut renderer, ON_SECOND);
    app.event(Event::Key { key: Key::Space, shift: false, command: false, repeat: false });
    let landed = (pitches(&mut app, FIRST), pitches(&mut app, SECOND));
    assert_eq!(landed, (vec![struck(ON_FIRST)], Vec::new()), "wanted the note struck by {ON_FIRST} on A while recording to land on A and nothing on B, the take ending once B was selected, so the one struck by {ON_SECOND} on B afterwards is never taken; got A's pitches then B's");
}
