use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::{Fill, Rect};
use bp::face::{CELL, Faced, PITCH, View};
use bp::fx::{Kind, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Project, Row, Track};
use support::{HEIGHT, LEVEL, WIDTH, call, centre, core, effect, face_rect, midi, painted};

const FIRST_EQ: usize = 2;
const SECOND_EQ: usize = 3;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const VOL_W: i32 = 28;
const COLUMN: i32 = TILE - BORDER + VOL_W + 2 * BORDER;
const BAR_W: i32 = 120;
const PICKED_BAND: &str = "BAND 2";
const DYNAMICS_TAB: (i32, i32) = (1, 15);

fn racked(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rack;
    project
}

fn twin_eqs() -> Project {
    racked(vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Eq), effect(Kind::Eq)])
}

fn open(project: &Project, open: usize) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0,\"open\":{open}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn read(app: &mut App, args: &str) -> Json {
    let reply = call(app, "read", args);
    assert!(!reply.failed, "wanted read {args} answered, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted read {args} to answer JSON, got {}", reply.text))
}

fn written(app: &mut App, args: &str) {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
}

fn open_row(app: &mut App) -> Option<String> {
    read(app, "{}").get("openRow").and_then(Json::as_str).map(String::from)
}

fn row_path(row: usize) -> Option<String> {
    Some(format!("tracks/0/rack/{row}"))
}

fn press(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
    painted(app);
}

fn undo(app: &mut App) {
    app.event(Event::Key { key: Key::Char('z'), shift: false, command: true, repeat: false });
    painted(app);
}

fn on_face(app: &mut App, cell: Rect) -> (i32, i32) {
    let face = face_rect(&painted(app));
    centre(Rect::new(face.x + cell.x, face.y + cell.y, cell.w, cell.h))
}

fn eq_cell(band: Option<&str>) -> Rect {
    let slot = Slot::new(Kind::Eq);
    Kind::Eq.knobs().iter().filter(|knob| band.is_none_or(|band| knob.band == band)).find_map(|knob| slot.automated_rect(knob.band, knob.name, View::default())).unwrap_or_else(|| panic!("wanted a knob of {band:?} on the EQ's first view"))
}

fn arm(app: &mut App) {
    let (x, y) = on_face(app, eq_cell(None));
    app.event(Event::Move { x, y });
    app.event(Event::RightDown { x, y });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
    painted(app);
}

fn armed_row(app: &mut App) -> Option<usize> {
    let before = read(app, r#"{"path":"tracks/0/curves"}"#).write();
    for y in RAIL..RAIL + 4 * TILE {
        press(app, (COLUMN + BAR_W / 2, y));
        let curves = read(app, r#"{"path":"tracks/0/curves"}"#);
        if curves.write() != before {
            return curves.as_array().and_then(|curves| curves.first()).and_then(|curve| curve.get("row")).and_then(Json::as_f64).map(|row| row as usize);
        }
    }
    panic!("wanted a press on the armed lane to lay a node")
}

fn face_fills(app: &mut App) -> Vec<Fill> {
    let fills = painted(app);
    let face = face_rect(&fills);
    fills.into_iter().filter(|fill| face.contains(fill.rect.x, fill.rect.y)).collect()
}

#[test]
fn undoing_the_removal_of_the_first_of_two_identical_eqs_leaves_the_open_face_and_the_armed_lane_on_the_second() {
    let mut app = open(&twin_eqs(), SECOND_EQ);
    arm(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{FIRST_EQ}","value":null}}"#));
    assert_eq!(open_row(&mut app), row_path(FIRST_EQ), "wanted the second EQ's face followed a row up as the first EQ was removed");
    undo(&mut app);
    assert_eq!(open_row(&mut app), row_path(SECOND_EQ), "wanted the undo to leave the face on the second EQ, back on row 3, not on the first EQ returned to row 2");
    assert_eq!(armed_row(&mut app), Some(SECOND_EQ), "wanted the armed lane still on the second EQ, so a node laid on it lands in a lane of row 3");
}

#[test]
fn an_agent_writing_two_identical_eqs_back_swapped_with_their_ids_carries_the_open_face_and_the_armed_lane_with_their_row() {
    let mut app = open(&twin_eqs(), SECOND_EQ);
    arm(&mut app);
    let rack = read(&mut app, r#"{"path":"tracks/0/rack"}"#);
    let mut rows = rack.as_array().map(<[Json]>::to_vec).unwrap_or_default();
    assert!(rows.len() == 4 && rows.iter().all(|row| row.get("id").and_then(Json::as_str).is_some()), "wanted the four rows read back each with its id, got {}", rack.write());
    rows.swap(FIRST_EQ, SECOND_EQ);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack","value":{}}}"#, Json::Array(rows).write()));
    assert_eq!(open_row(&mut app), row_path(FIRST_EQ), "wanted the face followed with the second EQ's id to row 2, where the agent wrote it");
    assert_eq!(armed_row(&mut app), Some(FIRST_EQ), "wanted the armed lane followed with its EQ to row 2, so a node laid on it lands in a lane of row 2");
}

#[test]
fn a_face_keeps_its_view_and_picked_band_through_a_write_only_while_it_shows_the_same_row() {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = Track { audio: true, rack: vec![effect(Kind::Eq), effect(Kind::Eq)], ..Track::blank() };
    let mut app = open(&project, 1);
    let plain = face_fills(&mut app);
    let band = on_face(&mut app, eq_cell(Some(PICKED_BAND)));
    press(&mut app, band);
    let (row, column) = DYNAMICS_TAB;
    let tab = on_face(&mut app, Rect::new(column * PITCH, (Slot::new(Kind::Eq).readout_rows() + row) * PITCH, CELL, CELL));
    press(&mut app, tab);
    let turned = face_fills(&mut app);
    assert!(turned != plain, "wanted band 2 picked and the DYN view turned to change the second EQ's face");
    written(&mut app, r#"{"path":"tracks/0/gain","value":0.5}"#);
    assert!(face_fills(&mut app) == turned, "wanted the second EQ's face to keep its DYN view and band 2 through a write that left it showing");
    written(&mut app, r#"{"path":"tracks/0/rack/1","value":null}"#);
    assert_eq!(open_row(&mut app), row_path(0), "wanted the first EQ shown once the second was removed");
    assert!(face_fills(&mut app) == plain, "wanted the first EQ's face on its own first view with no band picked, not the DYN view and band 2 of the EQ removed");
}
