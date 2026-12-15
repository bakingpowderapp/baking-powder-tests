use bp::app::{App, Event};
use bp::fx::Kind;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Project, Track};
use support::{HEIGHT, WIDTH, call, effect, session};

const KICK: &str = "Kick";
const SNARE: &str = "Snare";
const RENAMED: &str = "Kick Room";
const SELECTED: usize = 1;
const KICK_OPEN_ROW: i64 = 1;

fn song() -> Project {
    let mut project = Project::new();
    project.tracks = [KICK, SNARE].iter().map(|name| Track { name: String::from(*name), rack: vec![effect(Kind::Utility), effect(Kind::Delay)], ..Track::audio() }).collect();
    project
}

fn history(app: &mut App, redo: bool) {
    app.event(Event::Key { key: Key::Char('z'), shift: redo, command: true, repeat: false });
}

fn held(app: &mut App) -> (String, Vec<(String, Option<i64>)>) {
    let session = session(app);
    let project = Project::from_json(session.get("project").expect("wanted the session to hold the project")).expect("wanted the remembered project to read");
    let generators = session.get("generators").and_then(Json::as_array).unwrap_or(&[]);
    let open = |track: usize| generators.get(track).and_then(|generator| generator.get("open")).and_then(Json::as_i64);
    let selected = session.get("selected").and_then(Json::as_i64).unwrap_or(0) as usize;
    (project.tracks[selected].name.clone(), project.tracks.iter().enumerate().map(|(at, track)| (track.name.clone(), open(at))).collect())
}

fn state(selected: &str, tracks: [(&str, Option<i64>); 2]) -> (String, Vec<(String, Option<i64>)>) {
    (String::from(selected), tracks.iter().map(|(name, open)| (String::from(*name), *open)).collect())
}

#[test]
fn undoing_and_redoing_a_step_that_renames_a_track_and_moves_it_below_another_keeps_its_open_row_and_the_selection_on_their_own_tracks() {
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"selected\":{SELECTED},\"generators\":[{{\"open\":{KICK_OPEN_ROW}}},{{}}]}}", song().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    let written = call(&mut app, "write", &format!(r#"{{"edits":[{{"path":"tracks/0/name","value":"{RENAMED}"}},{{"path":"tracks/0","move":1}}]}}"#));
    assert!(!written.failed, "wanted {KICK} renamed and moved below {SNARE} in one step, got {}", written.text);
    let moved = state(SNARE, [(SNARE, None), (RENAMED, Some(KICK_OPEN_ROW))]);
    assert_eq!(held(&mut app), moved, "wanted {SNARE} still selected and {KICK}'s open row carried below {SNARE} with its track by the write");
    history(&mut app, false);
    assert_eq!(held(&mut app), state(SNARE, [(KICK, Some(KICK_OPEN_ROW)), (SNARE, None)]), "wanted the undo to keep {SNARE} selected and {KICK}'s open row on {KICK}, back above {SNARE} under its old name");
    history(&mut app, true);
    assert_eq!(held(&mut app), moved, "wanted the redo to keep {SNARE} selected and {KICK}'s open row on {RENAMED}, back below {SNARE}");
}
