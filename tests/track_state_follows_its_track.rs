use bp::app::{App, Event};
use bp::arp::Arp;
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::project::{Project, Track};
use support::{LEVEL, WIDTH, call, core, effect, midi, session};

const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const PITCH: i32 = TILE - BORDER;
const TALL: i32 = 1200;
const MIDI_ROW: i64 = 0;
const CORE_ROW: i64 = 1;
const DELAY_ROW: i64 = 2;
const SOLO: (i64, bool) = (CORE_ROW, false);

type Kept = (String, Option<i64>, Option<(i64, bool)>);

fn song(names: &[&str]) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, name) in names.iter().enumerate() {
        project.add_track_outside(at, Track { name: String::from(*name), rack: vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Delay)], ..Track::blank() });
    }
    project
}

fn opened(names: &[&str], state: &str) -> App {
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false{state}}}", song(names).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.draw(WIDTH, TALL);
    app.take_requests();
    app
}

fn dragged(app: &mut App, slot: usize, slots: i32) -> Json {
    let (x, y) = (TILE / 2, RAIL + slot as i32 * PITCH + 2 * BORDER);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Move { x, y: y + slots * PITCH });
    app.event(Event::Up { x, y: y + slots * PITCH });
    session(app)
}

fn held(session: &Json) -> (String, Vec<Kept>) {
    let project = Project::from_json(session.get("project").expect("wanted the session to hold the project")).expect("wanted the remembered project to read");
    let generators = session.get("generators").and_then(Json::as_array).unwrap_or(&[]);
    let selected = session.get("selected").and_then(Json::as_i64).unwrap_or(0) as usize;
    let open = |track: usize| if track == selected { session.get("open").and_then(Json::as_i64) } else { generators.get(track).and_then(|generator| generator.get("open")).and_then(Json::as_i64) };
    let solo = |track: usize| {
        let parts = generators.get(track)?.get("core")?.as_array()?;
        Some((parts.first()?.as_i64()?, parts.get(1)?.as_bool()?))
    };
    let kept = project.tracks.iter().enumerate().map(|(at, track)| (track.name.clone(), open(at), solo(at))).collect();
    (project.tracks[selected].name.clone(), kept)
}

fn state(selected: &str, tracks: &[(&str, Option<i64>, Option<(i64, bool)>)]) -> (String, Vec<Kept>) {
    (String::from(selected), tracks.iter().map(|(name, open, solo)| (String::from(*name), *open, *solo)).collect())
}

fn read(app: &mut App, args: &str) -> Json {
    let reply = call(app, "read", args);
    assert!(!reply.failed, "wanted read {args} answered, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted read {args} to answer JSON, got {}", reply.text))
}

#[test]
fn dragging_a_track_never_selected_to_the_top_leaves_each_tracks_open_row_and_core_solo_on_its_own_track() {
    let mut app = opened(&["A", "B", "C"], &format!(",\"selected\":1,\"open\":{MIDI_ROW},\"generators\":[{{\"core\":[{CORE_ROW},false],\"open\":{DELAY_ROW}}},{{\"open\":{MIDI_ROW}}}]"));
    let before = held(&session(&mut app));
    assert_eq!(before, state("B", &[("A", Some(DELAY_ROW), Some(SOLO)), ("B", Some(MIDI_ROW), None), ("C", None, None)]), "wanted A's open row and Core solo on A and B selected with its own open row before the drag");
    let dropped = held(&dragged(&mut app, 2, -2));
    assert_eq!(dropped, state("B", &[("C", None, None), ("A", Some(DELAY_ROW), Some(SOLO)), ("B", Some(MIDI_ROW), None)]), "wanted C dragged above A and B to take neither A's open row and Core solo nor anyone's, A to keep its own and B to stay selected with its own open row");
}

#[test]
fn an_agent_writing_the_tracks_list_in_a_new_order_with_their_ids_carries_the_selection_open_row_and_core_solo_with_their_track() {
    let mut app = opened(&["Bass", "Lead"], &format!(",\"selected\":0,\"open\":{DELAY_ROW},\"generators\":[{{\"core\":[{CORE_ROW},false],\"open\":{DELAY_ROW}}}]"));
    let tracks = read(&mut app, r#"{"path":"tracks"}"#);
    let [bass, lead] = tracks.as_array().unwrap_or(&[]) else {
        panic!("wanted Bass and Lead read back, got {}", tracks.write());
    };
    assert!(bass.get("id").and_then(Json::as_str).is_some() && lead.get("id").and_then(Json::as_str).is_some(), "wanted each track read with its id, got {}", tracks.write());
    let reordered = Json::Array(vec![lead.clone(), bass.clone()]).write();
    let written = call(&mut app, "write", &format!(r#"{{"path":"tracks","value":{reordered}}}"#));
    assert!(!written.failed, "wanted the tracks written back as Lead then Bass with their ids, got {}", written.text);
    let shown = (read(&mut app, r#"{"path":"selectedTrack"}"#).as_f64(), read(&mut app, r#"{"path":"openRow"}"#).as_str().map(String::from));
    assert_eq!(shown, (Some(1.0), Some(format!("tracks/1/rack/{DELAY_ROW}"))), "wanted selectedTrack and openRow to follow Bass to tracks/1");
    assert_eq!(held(&session(&mut app)), state("Bass", &[("Lead", None, None), ("Bass", Some(DELAY_ROW), Some(SOLO))]), "wanted the selection, Bass's open row and its Core solo carried with Bass below Lead, and Lead given none of them");
}
