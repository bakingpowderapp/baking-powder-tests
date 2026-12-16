use bp::app::{App, Opened};
use bp::arp::Arp;
use bp::fx::params::{Delay, DelayMode};
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::{Preset, Project, Row, Sound, Track};
use std::path::Path;
use support::{HEIGHT, LEVEL, WIDTH, call, core, effect, midi, painted};

const LONG_MS: f64 = 2000.0;
const SHORT_MS: f64 = 1000.0;
const QUIET: f64 = 0.12;
const EQ_ROW: usize = 2;
const EQ_LANDS_AT: usize = 3;

fn delay(ms: f64) -> Row {
    Row::Effect(Slot { params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: ms, time_r_ms: ms, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn song(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(0, Track { name: String::from("A"), rack, ..Track::blank() });
    project.identify();
    project
}

fn sound() -> String {
    Preset::Rack(Sound { rack: vec![core(LEVEL), delay(SHORT_MS), effect(Kind::Eq), effect(Kind::Reverb)], lfos: Vec::new() }).to_json().write()
}

fn open(project: &Project, open: usize) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0,\"open\":{open}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    painted(&mut app);
    app.take_requests();
    app
}

fn read(app: &mut App, args: &str) -> Json {
    let reply = call(app, "read", args);
    assert!(!reply.failed, "wanted read {args} answered, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted read {args} to answer JSON, got {}", reply.text))
}

fn rack_of(app: &mut App) -> Vec<(String, String)> {
    let rack = read(app, r#"{"path":"tracks/0/rack"}"#);
    let text = |row: &Json, key: &str| row.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
    rack.as_array().unwrap_or(&[]).iter().map(|row| (text(row, "kind"), text(row, "id"))).collect()
}

#[test]
fn a_dropped_sound_takes_for_each_row_the_id_of_the_first_standing_row_of_its_kind() {
    let project = song(vec![midi(Arp::DEFAULT), core(LEVEL), core(QUIET), effect(Kind::Eq), delay(LONG_MS), delay(SHORT_MS), effect(Kind::Chorus)]);
    let standing: Vec<String> = project.tracks[0].rack.iter().map(|row| String::from(row.id().as_str())).collect();
    let mut app = open(&project, 1);
    let opened = app.opened(String::from("Sound.json"), Some(&sound()), None);
    assert_eq!(opened, Opened::Preset, "wanted the sound to land on the track");
    app.draw(WIDTH, HEIGHT);
    let landed = rack_of(&mut app);
    let kinds: Vec<&str> = landed.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["midi", "core", "delay", "eq", "reverb"], "wanted the track's own MIDI row over the sound's Core, delay, EQ and reverb");
    let ids: Vec<&str> = landed.iter().map(|(_, id)| id.as_str()).collect();
    let wanted = [standing[0].as_str(), standing[1].as_str(), standing[4].as_str(), standing[3].as_str()];
    assert_eq!(ids[..4], wanted, "wanted the MIDI row kept, the sound's Core to be the first standing Core, not the quieter second, its delay the first standing delay though the second holds its very settings, and its EQ the standing EQ though it lands below the delay");
    assert!(!standing.iter().any(|id| id == ids[4]), "wanted the sound's reverb, a kind the track had none of, a new row with an id no standing row held, got {}", ids[4]);
}

#[test]
fn an_agent_loading_a_sound_leaves_the_open_face_on_the_eq_it_lands_on_below_the_delay() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("preset_rows_by_kind").join("Factory");
    let file = root.join("Instruments").join("Sound.json");
    std::fs::create_dir_all(file.parent().expect("wanted the preset's folder")).unwrap_or_else(|error| panic!("wanted {}: {error}", root.display()));
    std::fs::write(&file, sound()).unwrap_or_else(|error| panic!("wanted {} written: {error}", file.display()));
    let mut app = open(&song(vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Eq), delay(LONG_MS), effect(Kind::Chorus)]), EQ_ROW);
    app.factory(root.display().to_string());
    app.take_requests();
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/preset","value":{}}}"#, Json::String(file.display().to_string()).write()));
    assert!(!reply.failed, "wanted the sound loaded onto the track, got {}", reply.text);
    let open = read(&mut app, "{}").get("openRow").and_then(Json::as_str).map(String::from);
    assert_eq!(open, Some(format!("tracks/0/rack/{EQ_LANDS_AT}")), "wanted the EQ's face left open on the sound's EQ, the standing EQ re-patched, now below the delay");
}
