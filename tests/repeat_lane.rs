use bp::app::{App, Event};
use bp::arp::{Arp, Articulation};
use bp::division::Division;
use bp::draw::Rect;
use bp::face::{Faced, View};
use bp::fx::params::Repeat;
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Aim, Clip, Curve, Node, Note, Project, Row, TICKS_PER_BAR, TICKS_PER_BEAT, VELOCITY};
use support::{CORE_ROW, LEVEL, call, centre, clip_block, core, face_rect, midi, painted, session};

const ROW: usize = CORE_ROW + 1;
const BAND: &str = "ROLL";
const POSITION: &str = "POSITION";
const STORED: f64 = 20.0;
const LANE_REACH: f64 = 15.0;
const NEAR: f64 = 1e-3;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const VOL_W: i32 = 28;
const COLUMN: i32 = TILE - BORDER + VOL_W + 2 * BORDER;
const BAR_W: i32 = 120;
const LANE_H: i32 = TILE - 2 * BORDER;
const INTO_CELL: i32 = 10;
const PASTE_AT: i32 = 4 * TICKS_PER_BAR;
const LOW: f32 = 0.2;
const HIGH: f32 = 0.6;

fn wide() -> Row {
    let repeat = Repeat { every: Division::Bars2, length: Division::Sixteenth, position: STORED as usize, ..Repeat::DEFAULT };
    Row::Effect(Slot { params: Params::Repeat(repeat), ..Slot::new(Kind::Repeat) })
}

fn laned() -> Curve {
    Curve { aim: Aim::knob(ROW, BAND, POSITION), lfo: None, steps: 0, nodes: vec![Node { tick: TICKS_PER_BEAT, travel: LOW, bend: 0.0 }, Node { tick: 3 * TICKS_PER_BEAT, travel: HIGH, bend: 0.0 }] }
}

fn song(lane: bool, clip: bool) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL), wide()];
    if lane {
        project.tracks[0].automation.curves.push(laned());
    }
    if clip {
        let notes = vec![Note { pitch: 60, start: 0.0, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN }];
        project.tracks[0].clips.push(Clip { start: 0, length: TICKS_PER_BAR, label: String::new(), notes, file: None });
    }
    project
}

fn open(project: &Project, shown: bool) -> App {
    let open = if shown { format!("\"open\":{ROW},") } else { String::new() };
    let session = format!("{{\"project\":{},{open}\"palette\":false,\"keyboard\":false}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    painted(&mut app);
    app.take_requests();
    app
}

fn track(app: &mut App) -> Json {
    let reply = call(app, "read", r#"{"path":"tracks/0"}"#);
    assert!(!reply.failed, "wanted the track read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted the track read as JSON, got {}", reply.text))
}

fn slot_in(track: &Json) -> Option<f64> {
    track.get("rack").and_then(Json::as_array).and_then(|rack| rack.get(ROW)).and_then(|row| row.get("position")).and_then(Json::as_f64)
}

fn lanes_in(track: &Json) -> usize {
    track.get("curves").and_then(Json::as_array).map_or(0, <[Json]>::len)
}

fn position_cell(app: &mut App) -> (i32, i32) {
    let Row::Effect(slot) = wide() else {
        panic!("wanted the Repeat row");
    };
    let cell = slot.automated_rect(BAND, POSITION, View::default()).expect("wanted the POSITION cell on Repeat's face");
    let face = face_rect(&painted(app));
    centre(Rect::new(face.x + cell.x, face.y + cell.y, cell.w, cell.h))
}

fn press(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
    painted(app);
}

fn command(app: &mut App, key: char, shift: bool) {
    app.event(Event::Key { key: Key::Char(key), shift, command: true, repeat: false });
    painted(app);
}

fn armed(app: &mut App) {
    let (x, y) = position_cell(app);
    app.event(Event::Move { x, y });
    app.event(Event::RightDown { x, y });
    app.event(Event::Up { x, y });
    painted(app);
}

fn first_node_laid(app: &mut App) -> Option<i32> {
    let before = track(app).write();
    (RAIL..RAIL + 4 * TILE).find(|&y| {
        press(app, (COLUMN + BAR_W / 2, y));
        track(app).write() != before
    })
}

#[test]
fn the_song_plays_and_keeps_a_slot_past_what_a_lane_spells() {
    let mut app = open(&song(false, false), true);
    assert_eq!(slot_in(&track(&mut app)), Some(STORED), "wanted slot 20 of thirty-two read back as it was written");
    let reread = Project::from_json(&song(false, false).to_json()).expect("wanted the song to read");
    assert!(reread.tracks[0].rack[ROW] == wide(), "wanted the song to open with the slot it was saved with, got {:?}", reread.tracks[0].rack[ROW]);
}

#[test]
fn arming_position_shows_its_lane_and_leaves_the_slot() {
    let mut app = open(&song(false, false), true);
    let before = track(&mut app).write();
    armed(&mut app);
    assert_eq!(session(&mut app).get("auto").and_then(Json::as_str), Some("track"), "wanted a right press on POSITION to arm it and show the track's lanes");
    assert_eq!(track(&mut app).write(), before, "wanted arming POSITION to change nothing in the song, its slot 20 least of all");
}

#[test]
fn a_first_node_laid_on_positions_lane_sits_where_the_lane_reads_the_knob_and_leaves_the_stored_slot() {
    let mut app = open(&song(false, false), true);
    let before = track(&mut app);
    armed(&mut app);
    let laid = first_node_laid(&mut app);
    assert!(laid.is_some(), "wanted a press on the armed lane's line to lay a node");
    let after = track(&mut app);
    assert_eq!((slot_in(&after), lanes_in(&after)), (Some(STORED), 1), "wanted one lane on POSITION and the stored slot still 20, got {}", after.write());
    let node = after.get("curves").and_then(Json::as_array).and_then(|curves| curves.first()).and_then(|curve| curve.get("nodes")).and_then(Json::as_array).filter(|nodes| nodes.len() == 1).and_then(|nodes| nodes[0].get("value")).and_then(Json::as_f64);
    assert!(node.is_some_and(|value| (value - LANE_REACH).abs() < NEAR), "wanted the one node laid where the lane reads the knob, on 15, the highest slot a lane spells, no lane reaching slot 20, got {node:?} in {}", after.write());
    command(&mut app, 'z', false);
    assert_eq!(track(&mut app).write(), before.write(), "wanted undo to take the node back and leave the song as it was");
    command(&mut app, 'z', true);
    assert_eq!(slot_in(&track(&mut app)), Some(STORED), "wanted redo to bring the lane back and leave the stored slot at 20");
}

#[test]
fn a_press_on_position_under_a_lane_leaves_the_stored_slot() {
    let mut app = open(&song(true, false), true);
    let before = track(&mut app).write();
    let cell = position_cell(&mut app);
    press(&mut app, cell);
    assert_eq!(track(&mut app).write(), before, "wanted a press and release on POSITION, with a lane playing another slot, to leave the stored slot at 20 and the lane as it was");
    press(&mut app, cell);
    app.event(Event::Key { key: Key::Escape, shift: false, command: false, repeat: false });
    assert_eq!(track(&mut app).write(), before, "wanted a second press, opening the entry, and Escape to leave the song as it was");
}

#[test]
fn a_duplicate_and_a_paste_copy_positions_lane_and_leave_the_stored_slot() {
    let mut app = open(&song(true, true), false);
    let before = track(&mut app);
    let block = clip_block(&painted(&mut app));
    press(&mut app, centre(block));
    command(&mut app, 'd', false);
    let doubled = track(&mut app);
    assert!(doubled.write() != before.write(), "wanted the duplicate to change the track");
    assert_eq!(slot_in(&doubled), Some(STORED), "wanted the stored slot still 20 after a duplicate carried the lane along, got {}", doubled.write());
    command(&mut app, 'z', false);
    assert_eq!(track(&mut app).write(), before.write(), "wanted undo to leave the track as it was before the duplicate");
    let block = clip_block(&painted(&mut app));
    press(&mut app, centre(block));
    command(&mut app, 'c', false);
    press(&mut app, (COLUMN + (PASTE_AT / TICKS_PER_BAR) * BAR_W + INTO_CELL, RAIL + BORDER + LANE_H / 2));
    command(&mut app, 'v', false);
    let pasted = track(&mut app);
    assert!(pasted.write() != before.write(), "wanted the paste to change the track");
    assert_eq!(slot_in(&pasted), Some(STORED), "wanted the stored slot still 20 after a paste carried the lane along, got {}", pasted.write());
    command(&mut app, 'z', false);
    assert_eq!(slot_in(&track(&mut app)), Some(STORED), "wanted the stored slot still 20 after undoing the paste");
}

#[test]
fn an_agent_writing_beside_position_leaves_the_stored_slot() {
    let mut app = open(&song(true, false), true);
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/{ROW}/dice","value":0.5}}"#));
    assert!(!reply.failed, "wanted the dice written, got {}", reply.text);
    let after = track(&mut app);
    assert_eq!(slot_in(&after), Some(STORED), "wanted the stored slot still 20 after an agent turned DICE on the same row, got {}", after.write());
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/{ROW}/position","value":{STORED}}}"#));
    assert!(!reply.failed && !reply.text.contains("not kept"), "wanted slot 20 written by an agent kept as written, got {}", reply.text);
    assert_eq!(slot_in(&track(&mut app)), Some(STORED), "wanted slot 20 read back after an agent wrote it");
}
