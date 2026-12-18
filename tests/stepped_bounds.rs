use bp::app::{App, Event};
use bp::division::Division;
use bp::draw::{Fill, Rect, Tone};
use bp::face::{Face, Faced, H, Turn, View, W};
use bp::fx::params::ChorusN;
use bp::fx::{Kind, Params, Slot};
use bp::json::Json;
use bp::project::{DEFAULT_BPM, Project};
use support::{HEIGHT, WIDTH, call, painted};

const EIGHT: usize = ChorusN::MOST_VOICES;
const VOICES: (&str, &str) = ("CHORUS", "VOICES");
const DIVISION: (&str, &str) = ("CHORUS", "DIVISION");
const RATE: (&str, &str) = ("CHORUS", "RATE");
const SOURCE: (&str, &str) = ("SIGNAL", "SOURCE");
const CELLS: usize = 64;
const VIEW: View = View { page: 0, tray: None };
const FAST_BPM: f64 = 240.0;
const NAMES: [&str; 4] = ["off", "one", "two", "three"];
const WITHHELD: usize = 3;
const LAST_OFFERED: f64 = 2.0;
const OCTAVE_REACH: i64 = 2;
const PRESSES: usize = 3;
const OCTAVE: &str = "palette/0/octaveShift";
const FIRST_COLUMN: &str = r#"{"degree":1,"inversion":1}"#;

#[derive(Clone, Copy, Debug)]
enum Third {
    Left,
    Right,
}

fn chorus(voices: usize) -> Slot {
    Slot { params: Params::ChorusN(ChorusN { voices, ..ChorusN::DEFAULT }), ..Slot::new(Kind::ChorusN) }
}

fn synced(division: Division) -> Slot {
    Slot { params: Params::ChorusN(ChorusN { sync: true, division, ..ChorusN::DEFAULT }), ..Slot::new(Kind::ChorusN) }
}

fn free(division: Division) -> Slot {
    Slot { params: Params::ChorusN(ChorusN { sync: false, division, ..ChorusN::DEFAULT }), ..Slot::new(Kind::ChorusN) }
}

fn chorus_of(slot: &Slot) -> ChorusN {
    match slot.params {
        Params::ChorusN(chorus) => chorus,
        _ => panic!("wanted Chorus N's params"),
    }
}

fn voices(slot: &Slot) -> usize {
    chorus_of(slot).voices
}

fn cell_of(slot: &Slot, named: (&str, &str)) -> usize {
    (0..CELLS).find(|&cell| slot.setting_of(cell).is_some_and(|(band, param, _)| (band, param) == named)).unwrap_or_else(|| panic!("wanted a {named:?} cell on the face"))
}

fn area_of(slot: &Slot, cell: usize) -> Rect {
    let points: Vec<(i32, i32)> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| slot.index_at(x, y, VIEW) == Some(cell)).collect();
    let (left, right) = (points.iter().map(|p| p.0).min(), points.iter().map(|p| p.0).max());
    let (top, bottom) = (points.iter().map(|p| p.1).min(), points.iter().map(|p| p.1).max());
    match (left, right, top, bottom) {
        (Some(left), Some(right), Some(top), Some(bottom)) => Rect::new(left, top, right - left + 1, bottom - top + 1),
        _ => panic!("wanted cell {cell} shown on the face"),
    }
}

fn third(slot: &Slot, named: (&str, &str), side: Third) -> (i32, i32) {
    let area = area_of(slot, cell_of(slot, named));
    let x = match side {
        Third::Left => area.x + area.w / 6,
        Third::Right => area.x + area.w - 1 - area.w / 6,
    };
    (x, area.y + area.h / 2)
}

fn pressed(slot: &mut Slot, face: &mut Face, (x, y): (i32, i32)) -> bool {
    let down = slot.down(face, x, y, DEFAULT_BPM, &slot.clone());
    slot.up(face, x, y);
    down
}

fn picked_on(slot: &Slot, named: (&str, &str)) -> Face {
    let mut face = Face::new();
    slot.pick_setting(&mut face, cell_of(slot, named));
    face
}

#[test]
fn a_press_on_a_dead_end_of_the_voice_strip_does_nothing_and_picks_nothing() {
    for (count, side) in [(EIGHT, Third::Right), (1, Third::Left)] {
        let mut slot = chorus(count);
        let mut face = Face::new();
        let at = third(&slot, VOICES, side);
        assert!(!slot.down(&mut face, at.0, at.1, DEFAULT_BPM, &slot.clone()), "wanted a press on the {side:?} third of the voice strip at {count} voices refused");
        assert_eq!(voices(&slot), count, "wanted the voices left at {count}");
        assert_eq!(face.picked(), None, "wanted nothing picked by a refused press at {count} voices");
    }
}

#[test]
fn a_press_on_a_live_end_of_the_voice_strip_steps_one_voice_and_stops_at_eight() {
    let mut slot = chorus(EIGHT - 1);
    let mut face = Face::new();
    let right = third(&slot, VOICES, Third::Right);
    assert!(pressed(&mut slot, &mut face, right), "wanted a press on the right third at {} voices taken", EIGHT - 1);
    assert_eq!(voices(&slot), EIGHT, "wanted the press to step to {EIGHT} voices");
    assert!(!pressed(&mut slot, &mut face, right), "wanted the next press on the right third refused at {EIGHT} voices");
    assert_eq!(voices(&slot), EIGHT, "wanted the voices held at {EIGHT}, never wrapped round to one");
    let left = third(&slot, VOICES, Third::Left);
    assert!(pressed(&mut slot, &mut face, left), "wanted a press on the left third at {EIGHT} voices taken");
    assert_eq!(voices(&slot), EIGHT - 1, "wanted the left third to step down one voice");
}

#[test]
fn a_press_past_the_last_division_with_sync_off_changes_neither_sync_nor_division() {
    let last = *Division::ALL.last().expect("wanted divisions");
    let mut slot = free(last);
    let mut face = Face::new();
    let at = third(&slot, DIVISION, Third::Right);
    assert!(!slot.down(&mut face, at.0, at.1, DEFAULT_BPM, &slot.clone()), "wanted a press past the last division refused");
    let after = chorus_of(&slot);
    assert_eq!((after.sync, after.division), (false, last), "wanted sync left off and the division left at {}", last.name());
    assert_eq!(face.picked(), None, "wanted nothing picked by the refused press");
    let mut slot = free(last);
    let back = third(&slot, DIVISION, Third::Left);
    assert!(pressed(&mut slot, &mut face, back), "wanted a press on the left third taken");
    let after = chorus_of(&slot);
    assert!(after.sync && after.division != last, "wanted a live press to step back a division and turn sync on, got sync {} at {}", after.sync, after.division.name());
}

#[test]
fn a_nudge_past_eight_voices_leaves_eight_and_a_nudge_back_gives_seven() {
    let mut slot = chorus(EIGHT);
    let mut face = picked_on(&slot, VOICES);
    slot.nudge(&mut face, 1, false, DEFAULT_BPM, &slot.clone());
    assert_eq!(voices(&slot), EIGHT, "wanted a nudge up at {EIGHT} voices to leave {EIGHT}, never wrap to one");
    assert!(slot.nudge(&mut face, -1, false, DEFAULT_BPM, &slot.clone()), "wanted a nudge down taken");
    assert_eq!(voices(&slot), EIGHT - 1, "wanted a nudge down at {EIGHT} voices to give {}", EIGHT - 1);
    let mut slot = chorus(1);
    let mut face = picked_on(&slot, VOICES);
    slot.nudge(&mut face, -1, false, DEFAULT_BPM, &slot.clone());
    assert_eq!(voices(&slot), 1, "wanted a nudge down at one voice to leave one, never wrap to {EIGHT}");
}

#[test]
fn three_wheel_notches_up_from_six_voices_stop_at_eight() {
    let mut slot = chorus(6);
    let mut face = Face::new();
    let (x, y) = third(&slot, VOICES, Third::Right);
    slot.wheel(&mut face, x, y, Turn::Notches(3), false, DEFAULT_BPM, &slot.clone());
    assert_eq!(voices(&slot), EIGHT, "wanted three notches up from 6 voices to stop at {EIGHT}");
    slot.wheel(&mut face, x, y, Turn::Notches(-10), false, DEFAULT_BPM, &slot.clone());
    assert_eq!(voices(&slot), 1, "wanted ten notches down from {EIGHT} voices to stop at one");
}

#[test]
fn a_dead_third_reads_as_stuck_until_the_value_moves_off_its_end() {
    let slot = chorus(EIGHT);
    let face = Face::new();
    let (right, left) = (third(&slot, VOICES, Third::Right), third(&slot, VOICES, Third::Left));
    assert!(slot.stuck_at(&face, right.0, right.1), "wanted the right third stuck at {EIGHT} voices");
    assert!(!slot.stuck_at(&face, left.0, left.1), "wanted the left third live at {EIGHT} voices");
    let moved = chorus(EIGHT - 1);
    assert!(!moved.stuck_at(&face, right.0, right.1), "wanted the right third live again at {} voices", EIGHT - 1);
    let lowest = chorus(1);
    assert!(lowest.stuck_at(&face, left.0, left.1) && !lowest.stuck_at(&face, right.0, right.1), "wanted only the left third stuck at one voice");
}

#[test]
fn a_nudge_up_from_the_last_offered_name_leaves_it_when_the_last_name_is_withheld() {
    let mut slot = Slot::new(Kind::Sidechain);
    let source = cell_of(&slot, SOURCE);
    slot.assign(SOURCE.0, SOURCE.1, LAST_OFFERED).expect("wanted the SOURCE set");
    let mut face = Face::new();
    face.name_list(NAMES.iter().map(|name| String::from(*name)).collect(), Some(WITHHELD));
    face.pick(source);
    let value = |slot: &Slot| slot.setting_of(source).map(|(_, _, value)| value);
    slot.nudge(&mut face, 1, false, DEFAULT_BPM, &slot.clone());
    assert_eq!(value(&slot), Some(LAST_OFFERED), "wanted a nudge up from {} to stay there, {} withheld and nothing wrapped", NAMES[2], NAMES[WITHHELD]);
    assert!(slot.nudge(&mut face, -1, false, DEFAULT_BPM, &slot.clone()), "wanted a nudge down taken");
    assert_eq!(value(&slot), Some(LAST_OFFERED - 1.0), "wanted a nudge down to step back to {}", NAMES[1]);
}

#[test]
fn a_nudge_up_on_a_synced_rate_at_its_top_speed_leaves_sync_on() {
    let fastest = *Division::ALL.last().expect("wanted divisions");
    let mut slot = synced(fastest);
    let mut face = picked_on(&slot, RATE);
    slot.nudge(&mut face, 1, false, FAST_BPM, &slot.clone());
    let after = chorus_of(&slot);
    assert_eq!((after.sync, after.division), (true, fastest), "wanted a nudge up on a RATE synced past its top speed to leave sync on at {}", fastest.name());
    assert!(slot.nudge(&mut face, -1, false, FAST_BPM, &slot.clone()), "wanted a nudge down taken");
    assert!(!chorus_of(&slot).sync, "wanted a nudge down to take RATE off sync, as any live turn of it does");
}

fn palette_ground(fills: &[Fill]) -> Rect {
    fills.iter().filter(|fill| fill.tone == Tone::Ground && fill.rect.w < WIDTH).map(|fill| fill.rect).max_by_key(|rect| rect.w * rect.h).expect("wanted the palette's ground painted")
}

fn lit(fills: &[Fill], within: Rect) -> Vec<Rect> {
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && within.intersect(fill.rect) == fill.rect).map(|fill| fill.rect).collect()
}

fn octave(app: &mut App) -> Option<i64> {
    let reply = call(app, "read", &format!(r#"{{"path":"{OCTAVE}"}}"#));
    assert!(!reply.failed, "wanted {OCTAVE} read, got {}", reply.text);
    let read = bp::json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {OCTAVE} read as JSON, got {}", reply.text));
    read.as_i64().or_else(|| read.get("default").and_then(Json::as_i64))
}

fn written(app: &mut App, value: i64) {
    let reply = call(app, "write", &format!(r#"{{"path":"{OCTAVE}","value":{value}}}"#));
    assert!(!reply.failed, "wanted {OCTAVE} written as {value}, got {}", reply.text);
}

fn plus_octave_pill(app: &mut App) -> Rect {
    written(app, 0);
    let fills = painted(app);
    let ground = palette_ground(&fills);
    let before = lit(&fills, ground);
    written(app, 1);
    let after = lit(&painted(app), ground);
    let pills: Vec<Rect> = after.into_iter().filter(|rect| !before.contains(rect)).collect();
    written(app, 0);
    match pills[..] {
        [pill] => pill,
        _ => panic!("wanted one pill lit by the first column's octave going up one, got {pills:?}"),
    }
}

#[test]
fn the_palettes_plus_octave_pill_steps_one_octave_a_press_and_stops_at_plus_two() {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":true}}", Project::new().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    let entry = call(&mut app, "write", &format!(r#"{{"path":"palette","value":[{FIRST_COLUMN}]}}"#));
    assert!(!entry.failed, "wanted the first column's palette entry written, got {}", entry.text);
    app.draw(WIDTH, HEIGHT);
    let pill = plus_octave_pill(&mut app);
    let (x, y) = (pill.x + pill.w / 2, pill.y + pill.h / 2);
    let mut steps = Vec::new();
    for _ in 0..PRESSES {
        app.event(Event::Move { x, y });
        app.event(Event::Down { x, y, clicks: 1 });
        app.event(Event::Up { x, y });
        app.draw(WIDTH, HEIGHT);
        steps.push(octave(&mut app));
    }
    assert_eq!(steps, [Some(1), Some(OCTAVE_REACH), Some(OCTAVE_REACH)], "wanted three presses of + from 0 to go 1, 2 and stay at 2, never wrapping to 0");
    app.event(Event::Move { x, y });
    assert!(!app.event(Event::Down { x, y, clicks: 1 }), "wanted a press on + at +{OCTAVE_REACH} refused");
    app.event(Event::Up { x, y });
    assert_eq!(octave(&mut app), Some(OCTAVE_REACH), "wanted the octave left at +{OCTAVE_REACH}");
}
