use bp::app::{App, Event, Request};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::Project;
use support::{HEIGHT, WIDTH, list_left, painted, ruler_at};

const PATH: &str = "/tmp/loop-history-under-test.json";
const PLACED: &str = ",\"playheadBeat\":12,\"loopStartBeat\":8,\"loopEndBeat\":16";
const QUARTERS: &str = ",\"snap\":\"1/4\"";
const FILE_CELL_CENTRE: (i32, i32) = (60, 26);
const SETTINGS_UNDER_EXPORT_LOOP_CENTRE: (i32, i32) = (60, 421);
const LIST_ROWS_TOP: i32 = 90;
const ROW_PITCH: i32 = 33;
const ROW_MIDDLE: i32 = 14;
const OLDER_ROW: i32 = 1;
const INSIDE_ROW: i32 = 20;
const PLACED_MARKS: Marks = (Some(12.0), Some(8.0), Some(16.0));
const SECOND_BAR: Marks = (Some(4.0), Some(4.0), Some(8.0));
const NOWHERE: Marks = (None, None, None);
const IN_THE_SECOND_BAR: f64 = 5.0;

type Marks = (Option<f64>, Option<f64>, Option<f64>);

fn resumed(extra: &str) -> App {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false{extra}}}", Project::new().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn marks(document: &Json) -> Marks {
    let beat = |key: &str| document.get(key).and_then(Json::as_f64);
    (beat("playheadBeat"), beat("loopStartBeat"), beat("loopEndBeat"))
}

fn rewritten(app: &mut App) -> Option<Marks> {
    let text = app.take_requests().into_iter().rev().find_map(|request| if let Request::Remember { json } = request { Some(json) } else { None })?;
    Some(marks(&json::parse(&text).expect("wanted the session to parse")))
}

fn remembered(app: &mut App) -> Marks {
    rewritten(app).expect("wanted the session remembered")
}

fn command_z(app: &mut App, shift: bool) -> Option<Marks> {
    app.event(Event::Key { key: Key::Char('z'), shift, command: true, repeat: false });
    rewritten(app)
}

fn drag_on_the_ruler(app: &mut App, from: f64, to: f64) {
    let ((from, y), (to, _)) = (ruler_at(app, from), ruler_at(app, to));
    app.event(Event::Move { x: from, y });
    app.event(Event::Down { x: from, y, clicks: 1 });
    app.event(Event::Move { x: to, y });
    app.event(Event::Up { x: to, y });
}

fn double_click_on_the_ruler(app: &mut App, beat: f64) {
    let (x, y) = ruler_at(app, beat);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Down { x, y, clicks: 2 });
    app.event(Event::Up { x, y });
}

fn saved(app: &mut App) -> Json {
    app.event(Event::Key { key: Key::Char('s'), shift: false, command: true, repeat: false });
    let payloads: Vec<(String, u64)> = app.take_requests().into_iter().filter_map(|request| match request {
        Request::Write { json, save, .. } | Request::SaveAs { json, save } => Some((json, save)),
        _ => None,
    }).collect();
    let [(text, save)] = payloads.as_slice() else {
        panic!("wanted exactly one save request per press, got {}", payloads.len());
    };
    app.saved(String::from(PATH), *save);
    app.take_requests();
    json::parse(text).expect("wanted the saved file to parse")
}

fn versions(file: &Json) -> Vec<Json> {
    file.get("versions").and_then(Json::as_array).unwrap_or(&[]).to_vec()
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.draw(WIDTH, HEIGHT);
}

#[test]
fn undo_and_redo_take_a_loop_painted_on_the_ruler_back_and_forth() {
    let mut app = resumed(QUARTERS);
    drag_on_the_ruler(&mut app, 4.0, 7.0);
    assert_eq!(remembered(&mut app), SECOND_BAR, "wanted the loop painted across the second bar, play starting at it");
    assert_eq!(command_z(&mut app, false), Some(NOWHERE), "wanted undo to drop the painted loop and put play back at bar one");
    assert_eq!(command_z(&mut app, true), Some(SECOND_BAR), "wanted redo to bring the painted loop and its play start back");
}

#[test]
fn a_double_click_on_the_ruler_is_one_undo_step() {
    let mut app = resumed(PLACED);
    double_click_on_the_ruler(&mut app, IN_THE_SECOND_BAR);
    assert_eq!(remembered(&mut app), SECOND_BAR, "wanted the double-click to loop the second bar, play starting at it");
    assert_eq!(command_z(&mut app, false), Some(PLACED_MARKS), "wanted one undo to bring back the loop and play start from before the double-click, skipping its first click");
    assert_eq!(command_z(&mut app, false), None, "wanted nothing older to undo to");
    assert_eq!(command_z(&mut app, true), Some(SECOND_BAR), "wanted redo to bring the double-clicked bar's loop back");
}

#[test]
fn a_save_that_only_moves_the_loop_mints_a_version_holding_it() {
    let mut app = resumed(PLACED);
    let first = saved(&mut app);
    double_click_on_the_ruler(&mut app, IN_THE_SECOND_BAR);
    let second = saved(&mut app);
    let kept = versions(&second);
    assert_eq!((versions(&first).len(), kept.len()), (1, 2), "wanted a second version once the loop moved, with the song itself unchanged");
    assert_eq!(kept[0].get("project"), kept[1].get("project"), "wanted both versions to hold the same song");
    assert_eq!((marks(&kept[0]), marks(&kept[1])), (PLACED_MARKS, SECOND_BAR), "wanted each version to keep the loop and play start it was saved with");
}

#[test]
fn restoring_a_version_brings_back_its_loop() {
    let mut app = resumed(PLACED);
    saved(&mut app);
    double_click_on_the_ruler(&mut app, IN_THE_SECOND_BAR);
    saved(&mut app);
    click(&mut app, FILE_CELL_CENTRE);
    click(&mut app, SETTINGS_UNDER_EXPORT_LOOP_CENTRE);
    let left = list_left(&painted(&mut app), LIST_ROWS_TOP);
    app.take_requests();
    click(&mut app, (left + INSIDE_ROW, LIST_ROWS_TOP + ROW_PITCH * OLDER_ROW + ROW_MIDDLE));
    assert_eq!(remembered(&mut app), PLACED_MARKS, "wanted the older save's loop and play start back once it was restored");
    assert_eq!(command_z(&mut app, false), Some(SECOND_BAR), "wanted undo to return the loop from before the restore");
}
