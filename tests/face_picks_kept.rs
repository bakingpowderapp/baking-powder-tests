use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::{Fill, Rect};
use bp::face::{Faced, View};
use bp::fx::{Kind, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::Project;
use support::{HEIGHT, LEVEL, WIDTH, call, centre, core, effect, face_rect, midi, painted, without_row_ids};

const CHORUS: usize = 2;
const OTHER_TRACK: usize = 1;
const RATE: &str = "RATE";
const SYNC: &str = "bands[0].chorus.sync";
const GAIN: f64 = 0.5;
const PICK_KEYS: [Key; 3] = [Key::Up, Key::Return, Key::Delete];

fn song() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(2);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Chorus)];
    project
}

fn open(project: &Project) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0,\"open\":{CHORUS}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn rate_knob() -> (String, Rect) {
    let slot = Slot::new(Kind::Chorus);
    let found = Kind::Chorus.knobs().iter().filter(|knob| knob.name == RATE).find_map(|knob| slot.automated_rect(knob.band, knob.name, View::default()).map(|cell| (format!("tracks/0/rack/{CHORUS}/{}", knob.path), cell)));
    found.expect("wanted RATE on the chorus's first view")
}

fn key(app: &mut App, key: Key, command: bool) {
    app.event(Event::Key { key, shift: false, command, repeat: false });
}

fn written(app: &mut App, args: &str) {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read back, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read back as JSON, got {}", reply.text))
}

fn value(app: &mut App, path: &str) -> Json {
    let read = read(app, path);
    match read.get("stored") {
        Some(Json::Bool(false)) => read.get("default").cloned().unwrap_or_else(|| panic!("wanted {path}'s default named while unstored, got {read:?}")),
        _ => read,
    }
}

fn face_fills(app: &mut App) -> Vec<Fill> {
    app.event(Event::Leave);
    let fills = painted(app);
    let face = face_rect(&fills);
    fills.into_iter().filter(|fill| face.contains(fill.rect.x, fill.rect.y)).collect()
}

fn pick_rate(app: &mut App) -> Vec<Fill> {
    let unpicked = face_fills(app);
    let face = face_rect(&painted(app));
    let (_, cell) = rate_knob();
    let (x, y) = centre(Rect::new(face.x + cell.x, face.y + cell.y, cell.w, cell.h));
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    let picked = face_fills(app);
    assert!(picked != unpicked, "wanted a click on RATE to outline it");
    picked
}

fn nudged_up(app: &mut App) -> (Json, Json) {
    let (path, _) = rate_knob();
    let before = value(app, &path);
    key(app, Key::Up, false);
    (before, value(app, &path))
}

fn turned_rate(project: &Project) -> App {
    let mut app = open(project);
    pick_rate(&mut app);
    let (default, turned) = nudged_up(&mut app);
    assert!(turned != default, "wanted Up to turn the picked RATE away from its default");
    app
}

fn rows(app: &mut App) -> Json {
    without_row_ids(&read(app, "tracks/0"))
}

fn other_gain() -> String {
    format!("tracks/{OTHER_TRACK}/gain")
}

#[test]
fn a_picked_knob_stays_outlined_and_keyed_when_an_agent_writes_another_tracks_gain() {
    let mut app = open(&song());
    let picked = pick_rate(&mut app);
    written(&mut app, &format!(r#"{{"path":"{}","value":{GAIN}}}"#, other_gain()));
    assert!(face_fills(&mut app) == picked, "wanted RATE still outlined after an agent wrote another track's gain");
    let (before, after) = nudged_up(&mut app);
    assert!(after != before, "wanted Up to turn the still-picked RATE after the write, got {before:?} both times");
}

#[test]
fn a_write_that_puts_another_control_where_the_picked_knob_was_leaves_nothing_picked() {
    let project = song();
    let (mut app, mut twin) = (turned_rate(&project), turned_rate(&project));
    key(&mut twin, Key::Escape, false);
    for app in [&mut app, &mut twin] {
        written(app, &format!(r#"{{"path":"tracks/0/rack/{CHORUS}/{SYNC}","value":true}}"#));
    }
    assert!(face_fills(&mut app) == face_fills(&mut twin), "wanted no outline once SYNC put DIVISION where the picked RATE was, as on a face whose pick was let go");
    for pressed in PICK_KEYS {
        key(&mut app, pressed, false);
        key(&mut twin, pressed, false);
        assert_eq!(rows(&mut app), rows(&mut twin), "wanted {pressed:?} to do what it does with nothing picked, not reach the RATE that SYNC took off the face");
        assert!(face_fills(&mut app) == face_fills(&mut twin), "wanted {pressed:?} to leave the face as it does with nothing picked");
    }
}

#[test]
fn a_picked_knob_stays_outlined_and_keyed_when_the_agents_write_is_undone() {
    let mut app = open(&song());
    let picked = pick_rate(&mut app);
    let gain = value(&mut app, &other_gain());
    written(&mut app, &format!(r#"{{"path":"{}","value":{GAIN}}}"#, other_gain()));
    key(&mut app, Key::Char('z'), true);
    assert_eq!(value(&mut app, &other_gain()), gain, "wanted the undo to take back the agent's gain write");
    assert!(face_fills(&mut app) == picked, "wanted RATE still outlined after the undo left its row in place");
    let (before, after) = nudged_up(&mut app);
    assert!(after != before, "wanted Up to turn the still-picked RATE after the undo, got {before:?} both times");
}
