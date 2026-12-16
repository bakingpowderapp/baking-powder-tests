use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::{Fill, Rect};
use bp::face::{CELL, Faced, H, PITCH, View};
use bp::fx::{Kind, Slot};
use bp::json::{self, Json};
use bp::project::{Aim, Curve, Node, Project};
use support::{HEIGHT, LEVEL, WIDTH, call, centre, core, effect, face_rect, midi, painted};

const FIRST_DELAY: usize = 2;
const SECOND_DELAY: usize = 3;
const CURVED: f32 = 0.2;
const LIFT: f64 = -8.0;
const LIFTS: usize = 4;
const RACK_X: i32 = 6;
const RACK_SHORT_OF_FACE: i32 = 10;
const HEAD: i32 = 2;

fn knob() -> (&'static str, &'static str, Rect) {
    let slot = Slot::new(Kind::Delay);
    Kind::Delay.knobs().iter().find_map(|knob| slot.automated_rect(knob.band, knob.name, View::default()).map(|cell| (knob.band, knob.name, cell))).expect("wanted a knob on the delay's first view")
}

fn curve(row: usize) -> Curve {
    let (band, name, _) = knob();
    Curve { aim: Aim::knob(row, band, name), lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel: CURVED, bend: 0.0 }] }
}

fn two_delays(curved: &[usize]) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Delay), effect(Kind::Delay)];
    project.tracks[0].automation.curves = curved.iter().map(|&row| curve(row)).collect();
    project
}

fn open(project: &Project, open: usize) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0,\"open\":{open}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn written(app: &mut App, args: &str) {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
}

fn open_row(app: &mut App) -> Option<String> {
    let reply = call(app, "read", "{}");
    assert!(!reply.failed, "wanted the read answered, got {}", reply.text);
    json::parse(&reply.text).and_then(|read| read.get("openRow").and_then(Json::as_str).map(String::from))
}

fn row_path(row: usize) -> Option<String> {
    Some(format!("tracks/0/rack/{row}"))
}

fn face_fills(app: &mut App) -> Vec<Fill> {
    app.event(Event::Leave);
    let fills = painted(app);
    let face = face_rect(&fills);
    fills.into_iter().filter(|fill| face.contains(fill.rect.x, fill.rect.y)).collect()
}

fn turn_knob(app: &mut App) {
    let face = face_rect(&painted(app));
    let (_, _, cell) = knob();
    let (x, y) = centre(Rect::new(face.x + cell.x, face.y + cell.y, cell.w, cell.h));
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    for _ in 0..LIFTS {
        app.event(Event::Drag { x: f64::from(x), y: f64::from(y), dx: 0.0, dy: LIFT });
    }
    app.event(Event::Up { x, y });
    painted(app);
}

fn turned_on_the_second_delay(app: &mut App) -> (Vec<Fill>, Vec<Fill>) {
    let curved = face_fills(app);
    turn_knob(app);
    written(app, r#"{"path":"tracks/0/gain","value":0.5}"#);
    let turned = face_fills(app);
    assert!(turned != curved, "wanted the second delay's turned knob shown over its curve while stopped, through a write that moved no row");
    (curved, turned)
}

fn rack_slot(app: &mut App, row: usize) -> (Rect, i32) {
    let face = face_rect(&painted(app));
    let rack = Rect::new(RACK_X, face.y, face.x - RACK_SHORT_OF_FACE, H);
    (rack, rack.y + (HEAD + row as i32 - 1) * PITCH + CELL / 2)
}

fn open_by_name(app: &mut App, row: usize) {
    let (rack, y) = rack_slot(app, row);
    let x = rack.x + rack.w / 2;
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
    painted(app);
}

fn drag_row(app: &mut App, from: usize, to: usize) {
    let ((rack, y), (_, to_y)) = (rack_slot(app, from), rack_slot(app, to));
    let x = rack.x + CELL / 2;
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Move { x, y: (y + to_y) / 2 });
    app.event(Event::Move { x, y: to_y });
    app.event(Event::Up { x, y: to_y });
    app.event(Event::Leave);
    painted(app);
}

#[test]
fn a_knob_left_turned_while_stopped_keeps_its_value_on_its_row_when_an_agent_removes_the_row_above() {
    let mut app = open(&two_delays(&[SECOND_DELAY]), SECOND_DELAY);
    let (_, turned) = turned_on_the_second_delay(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{FIRST_DELAY}","value":null}}"#));
    assert_eq!(open_row(&mut app), row_path(FIRST_DELAY), "wanted the second delay's face followed a row up as the first delay was removed");
    assert!(face_fills(&mut app) == turned, "wanted the second delay to keep its turned knob over its curve on row 2, not let go because the knob's row moved up a place");
}

#[test]
fn a_knob_left_turned_while_stopped_stays_on_its_own_delay_when_an_agent_moves_its_twin_below_it() {
    let mut app = open(&two_delays(&[FIRST_DELAY, SECOND_DELAY]), SECOND_DELAY);
    let (curved, turned) = turned_on_the_second_delay(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{FIRST_DELAY}","move":{SECOND_DELAY}}}"#));
    assert_eq!(open_row(&mut app), row_path(FIRST_DELAY), "wanted the second delay's face followed to row 2 as the first delay moved below it");
    assert!(face_fills(&mut app) == turned, "wanted the second delay to keep its turned knob over its curve on row 2");
    open_by_name(&mut app, SECOND_DELAY);
    assert_eq!(open_row(&mut app), row_path(SECOND_DELAY), "wanted a press on row 3's name to open the first delay, now there");
    assert!(face_fills(&mut app) == curved, "wanted the first delay, now on row 3, to show its own curve, not the knob turned on the second delay that sat on row 3 before the move");
}

#[test]
fn a_knob_left_turned_while_stopped_keeps_its_value_when_the_person_drags_its_row_up_a_place() {
    let mut app = open(&two_delays(&[SECOND_DELAY]), SECOND_DELAY);
    let (_, turned) = turned_on_the_second_delay(&mut app);
    drag_row(&mut app, SECOND_DELAY, FIRST_DELAY);
    assert_eq!(open_row(&mut app), row_path(FIRST_DELAY), "wanted the second delay's face carried up to row 2 with its row");
    assert!(face_fills(&mut app) == turned, "wanted the second delay to keep its turned knob over its curve on row 2, not let go because the person dragged its row up a place");
}
