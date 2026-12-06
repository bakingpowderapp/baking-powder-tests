use bp::app::{App, Event};
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{FRAME, LABEL_SCALE, READOUT_SCALE};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Clip, Project, TICKS_PER_BEAT, Track};
use std::collections::HashSet;
use support::{RATE, call, centre, clip_block, painted, resumed_reading, wav, wave_body};

const PATH: &str = "/x/tone.wav";
const NAME: &str = "tone";
const WAVE: &str = "tracks/0/clips/0/wave";
const FILE_SECONDS: f64 = 4.0;
const HELD: i16 = 16_384;
const BEATS: i32 = 8;
const AWAY: (i32, i32) = (5, 5);
const STEP_DB: f64 = 0.1;
const COARSE_DB: f64 = 1.0;
const FLOOR_DB: f64 = -60.0;
const FROM: f64 = 1.0;
const TO: f64 = 2.0;
const REACH: f64 = 0.5;
const SHALLOW: f64 = 0.3;
const LOWERED: f64 = 0.25;
const RAISED: f64 = 0.7;
const MOVED_FROM: f64 = 0.5;
const MOVED_TO: f64 = 2.5;
const FADED: (f64, f64) = (0.5, 2.5);
const OVER_FADE: (f64, f64) = (0.8, 1.2);
const NODE: i32 = 9;
const LIFT: i32 = 40;
const PRESSES: usize = 70;
const ROUNDED: f64 = 1e-9;
const CEILING_DESC: &str = "Drag sets how loud it may play; SHIFT-press or Delete removes it";
const CEILING_EDGE_DESC: &str = "Drag to move this end; SHIFT-press or Delete removes the box";
const SELECT_DESC: &str = "Drag across to select, SHIFT-drag to box a ceiling; the lane below sets its level";
const FADE_SELECT_DESC: &str = "Drag across to select, SHIFT-drag to box a ceiling; the fade's middle node bends it";
const IN_BEND_DESC: &str = "Up lifts the level sooner, down holds it back longer; SHIFT-press straightens it";

type Boxed = (f64, f64, f64);

#[derive(Clone, Copy)]
struct View {
    body: Rect,
    middle: i32,
    half: i32,
}

struct Outline {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

fn open() -> App {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = Track::audio();
    project.tracks[0].clips = vec![Clip::audio(0, BEATS * TICKS_PER_BEAT, String::from(NAME), String::from(NAME))];
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"automation\":false,\"beat_w\":120,\"aside\":\"spectrum\",\"origins\":[{{\"name\":\"{NAME}\",\"from\":\"{PATH}\"}}]}}", project.to_json().write());
    let mut app = resumed_reading(&session, &wav(&vec![HELD; (FILE_SECONDS * f64::from(RATE)) as usize]));
    let (x, y) = centre(clip_block(&painted(&mut app)));
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    park(&mut app);
    app
}

fn view(app: &mut App) -> View {
    let body = wave_body(&painted(app));
    View { body, middle: body.y + body.h / 2, half: body.h / 2 }
}

fn park(app: &mut App) {
    app.event(Event::Move { x: AWAY.0, y: AWAY.1 });
}

fn x_at(view: View, seconds: f64) -> i32 {
    view.body.x + (seconds / FILE_SECONDS * f64::from(view.body.w)).round() as i32
}

fn pixel(view: View) -> f64 {
    1.5 * FILE_SECONDS / f64::from(view.body.w)
}

fn near(got: f64, wanted: f64, view: View) -> bool {
    (got - wanted).abs() <= pixel(view)
}

fn reach_px(view: View, reach: f64) -> i32 {
    (reach * f64::from(view.half)).round() as i32
}

fn above(view: View, reach: f64) -> i32 {
    view.middle - 1 - reach_px(view, reach)
}

fn below(view: View, reach: f64) -> i32 {
    view.middle + reach_px(view, reach)
}

fn stepped(db: f64) -> f64 {
    ((db / STEP_DB).round() * STEP_DB).clamp(FLOOR_DB, 0.0)
}

fn level_at(view: View, reach: f64) -> f64 {
    stepped(20.0 * (f64::from(reach_px(view, reach)) / f64::from(view.half)).log10())
}

fn on_step(level: f64) -> bool {
    ((level / STEP_DB).round() * STEP_DB - level).abs() < ROUNDED
}

fn outline(view: View, (from, to, level): Boxed) -> Outline {
    let reach = (10f64.powf(level / 20.0) * f64::from(view.half)).round().clamp(0.0, f64::from(view.half)) as i32;
    Outline { left: x_at(view, from), right: x_at(view, to) - 1, top: view.middle - reach - 1, bottom: view.middle + reach }
}

fn modifiers(app: &mut App, shift: bool) {
    app.event(Event::Modifiers { shift, command: false });
}

fn drag(app: &mut App, from: (i32, i32), to: (i32, i32), shift: bool) {
    modifiers(app, shift);
    app.event(Event::Move { x: from.0, y: from.1 });
    app.event(Event::Down { x: from.0, y: from.1, clicks: 1 });
    app.event(Event::Move { x: (from.0 + to.0) / 2, y: (from.1 + to.1) / 2 });
    app.event(Event::Move { x: to.0, y: to.1 });
    app.event(Event::Up { x: to.0, y: to.1 });
    modifiers(app, false);
    park(app);
}

fn press(app: &mut App, (x, y): (i32, i32), clicks: i32, shift: bool) {
    modifiers(app, shift);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks });
    app.event(Event::Up { x, y });
    modifiers(app, false);
    park(app);
}

fn key(app: &mut App, key: Key, shift: bool) {
    app.event(Event::Key { key, shift, command: false, repeat: false });
}

fn undo(app: &mut App) {
    app.event(Event::Key { key: Key::Char('z'), shift: false, command: true, repeat: false });
}

fn redo(app: &mut App) {
    app.event(Event::Key { key: Key::Char('z'), shift: true, command: true, repeat: false });
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read, got {}", reply.text))
}

fn ceilings(app: &mut App) -> Vec<Boxed> {
    let wave = read(app, WAVE);
    let number = |item: &Json, key: &str| item.get(key).and_then(Json::as_f64);
    wave.get("ceilings").and_then(Json::as_array).map(|list| list.iter().filter_map(|item| Some((number(item, "fromSeconds")?, number(item, "toSeconds")?, number(item, "levelDb")?))).collect()).unwrap_or_default()
}

fn only(app: &mut App) -> Boxed {
    let boxes = ceilings(app);
    let [boxed] = boxes[..] else {
        panic!("wanted one box on the wave, found {boxes:?}");
    };
    boxed
}

fn drawn(app: &mut App, view: View) -> Boxed {
    drag(app, (x_at(view, FROM), above(view, REACH)), (x_at(view, TO), above(view, SHALLOW)), true);
    only(app)
}

fn same(got: Boxed, wanted: Boxed) -> bool {
    (got.0 - wanted.0).abs() < ROUNDED && (got.1 - wanted.1).abs() < ROUNDED && (got.2 - wanted.2).abs() < ROUNDED
}

fn written(app: &mut App, path: &str, value: &str) {
    let reply = call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#));
    assert!(!reply.failed, "wanted {value} written at {path}, got {}", reply.text);
}

fn faded(app: &mut App, key: &str) {
    written(app, &format!("{WAVE}/{key}"), &format!(r#"{{"fromSeconds":{},"toSeconds":{}}}"#, FADED.0, FADED.1));
}

fn fade(app: &mut App, key: &str) -> (Option<f64>, Option<f64>, f64) {
    let fade = read(app, &format!("{WAVE}/{key}"));
    let number = |name: &str| fade.get(name).and_then(Json::as_f64);
    (number("fromSeconds"), number("toSeconds"), number("bend").unwrap_or(0.0))
}

fn middle_node(app: &mut App, view: View) -> Rect {
    park(app);
    let body = view.body;
    let rims: Vec<Rect> = painted(app).iter().filter(|fill| fill.tone == Tone::Ink100 && (fill.rect.w, fill.rect.h) == (NODE, FRAME) && body.intersect(fill.rect) == fill.rect).map(|fill| fill.rect).collect();
    let [top, bottom] = rims.as_slice() else {
        panic!("wanted one fade's middle node painted as a ring, found {} rims: {rims:?}", rims.len());
    };
    assert_eq!(bottom.y, top.y + NODE - FRAME, "wanted the ring's two rims one node apart, got {rims:?}");
    Rect::new(top.x, top.y, NODE, NODE)
}

fn lift(app: &mut App, node: Rect, by: i32) {
    let (x, y) = centre(node);
    drag(app, (x, y), (x, y - by), false);
}

fn shown(fills: &[Fill], text: &str, scale: i32) -> bool {
    let mut list = DrawList::new();
    list.text(0, 0, text, Tone::Ink75, scale);
    let runs: Vec<Rect> = list.fills().iter().map(|fill| fill.rect).collect();
    let Some(&anchor) = runs.first() else {
        return false;
    };
    let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == Tone::Ink75).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
    inked.iter().filter(|&&(_, _, w, h)| (w, h) == (anchor.w, anchor.h)).any(|&(x, y, _, _)| runs.iter().all(|run| inked.contains(&(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h))))
}

fn hovered(app: &mut App, (x, y): (i32, i32)) -> Vec<Fill> {
    app.event(Event::Move { x, y });
    painted(app)
}

fn named(fills: &[Fill], name: &str) -> bool {
    shown(fills, name, READOUT_SCALE)
}

fn unsaid<'a>(fills: &[Fill], desc: &'a str) -> Vec<&'a str> {
    desc.split(' ').filter(|word| !shown(fills, word, LABEL_SCALE)).collect()
}

#[test]
fn a_shift_drag_across_the_wave_draws_a_box_whose_top_edge_under_the_pointer_is_the_ceiling() {
    let mut app = open();
    let view = view(&mut app);
    let (from, to, level) = drawn(&mut app, view);
    assert!(near(from, FROM, view) && near(to, TO, view), "wanted the box from where the drag started, {FROM} s, to where it ended, {TO} s, got {from} to {to}");
    let wanted = level_at(view, REACH);
    assert!((level - wanted).abs() < ROUNDED, "wanted the box's ceiling at the drag's highest point, {wanted} dB in 0.1 dB steps, got {level}");
}

#[test]
fn a_shift_drag_below_the_middle_draws_the_same_box_mirrored() {
    let mut app = open();
    let view = view(&mut app);
    let over = drawn(&mut app, view);
    undo(&mut app);
    drag(&mut app, (x_at(view, FROM), below(view, REACH)), (x_at(view, TO), below(view, SHALLOW)), true);
    let under = only(&mut app);
    assert!(same(under, over), "wanted a SHIFT-drag as far below the middle to draw the same box as above it, {over:?}, got {under:?}");
}

#[test]
fn a_shift_drag_over_a_fade_draws_a_box_and_leaves_the_fade_unbent() {
    let mut app = open();
    let view = view(&mut app);
    faded(&mut app, "fadeIn");
    let before = fade(&mut app, "fadeIn");
    drag(&mut app, (x_at(view, OVER_FADE.0), above(view, REACH)), (x_at(view, OVER_FADE.1), above(view, REACH)), true);
    let (from, to, level) = only(&mut app);
    assert!(near(from, OVER_FADE.0, view) && near(to, OVER_FADE.1, view) && (level - level_at(view, REACH)).abs() < ROUNDED, "wanted a box drawn across the fade from {} s to {} s at {} dB, got {from} to {to} at {level}", OVER_FADE.0, OVER_FADE.1, level_at(view, REACH));
    assert_eq!(fade(&mut app, "fadeIn"), before, "wanted the fade under the SHIFT-drag left as it was, unbent");
}

#[test]
fn dragging_the_top_edge_sets_the_ceiling_under_the_pointer_in_tenth_of_a_decibel_steps() {
    let mut app = open();
    let view = view(&mut app);
    let boxed = drawn(&mut app, view);
    let edge = outline(view, boxed);
    let x = (edge.left + edge.right) / 2;
    drag(&mut app, (x, edge.top), (x, above(view, LOWERED)), false);
    let moved = only(&mut app);
    assert!(moved.0 == boxed.0 && moved.1 == boxed.1, "wanted the top edge's drag to leave the box's ends, got {moved:?} from {boxed:?}");
    assert!(on_step(moved.2) && moved.2 < boxed.2, "wanted the ceiling lowered in 0.1 dB steps, got {} dB from {} dB", moved.2, boxed.2);
    let top = outline(view, moved).top;
    assert!((top - above(view, LOWERED)).abs() <= 1, "wanted the top edge where the pointer left it, y {}, got y {top}", above(view, LOWERED));
}

#[test]
fn dragging_the_bottom_edge_sets_the_same_ceiling_mirrored() {
    let mut app = open();
    let view = view(&mut app);
    let boxed = drawn(&mut app, view);
    let edge = outline(view, boxed);
    let x = (edge.left + edge.right) / 2;
    drag(&mut app, (x, edge.bottom), (x, below(view, RAISED)), false);
    let moved = only(&mut app);
    assert!(on_step(moved.2) && moved.2 > boxed.2, "wanted the bottom edge pulled away from the middle to raise the ceiling in 0.1 dB steps, got {} dB from {} dB", moved.2, boxed.2);
    let bottom = outline(view, moved).bottom;
    assert!((bottom - below(view, RAISED)).abs() <= 1, "wanted the bottom edge where the pointer left it, y {}, got y {bottom}", below(view, RAISED));
}

#[test]
fn dragging_the_left_or_right_edge_moves_that_end() {
    let mut app = open();
    let view = view(&mut app);
    let boxed = drawn(&mut app, view);
    let edge = outline(view, boxed);
    drag(&mut app, (edge.left, view.middle), (x_at(view, MOVED_FROM), view.middle), false);
    let started = only(&mut app);
    assert!(near(started.0, MOVED_FROM, view) && started.1 == boxed.1 && started.2 == boxed.2, "wanted the left edge's drag to move the start to {MOVED_FROM} s and leave the rest, got {started:?} from {boxed:?}");
    let edge = outline(view, started);
    drag(&mut app, (edge.right, view.middle), (x_at(view, MOVED_TO), view.middle), false);
    let ended = only(&mut app);
    assert!(near(ended.1, MOVED_TO, view) && ended.0 == started.0 && ended.2 == started.2, "wanted the right edge's drag to move the end to {MOVED_TO} s and leave the rest, got {ended:?} from {started:?}");
}

#[test]
fn up_and_down_nudge_a_picked_box_a_tenth_of_a_decibel_and_with_shift_a_whole_one_within_minus_60_and_0() {
    let mut app = open();
    let view = view(&mut app);
    let (_, _, level) = drawn(&mut app, view);
    let nudged = |app: &mut App, key_pressed: Key, shift: bool| {
        key(app, key_pressed, shift);
        only(app).2
    };
    let up = nudged(&mut app, Key::Up, false);
    assert!((up - (level + STEP_DB)).abs() < ROUNDED, "wanted Up to lift the picked box {STEP_DB} dB from {level}, got {up}");
    let coarse = nudged(&mut app, Key::Up, true);
    assert!((coarse - (up + COARSE_DB)).abs() < ROUNDED, "wanted SHIFT-Up to lift it {COARSE_DB} dB from {up}, got {coarse}");
    let down = nudged(&mut app, Key::Down, false);
    assert!((down - (coarse - STEP_DB)).abs() < ROUNDED, "wanted Down to lower it {STEP_DB} dB from {coarse}, got {down}");
    for _ in 0..PRESSES {
        key(&mut app, Key::Up, true);
    }
    assert_eq!(only(&mut app).2, 0.0, "wanted SHIFT-Up to stop at 0 dB");
    for _ in 0..PRESSES {
        key(&mut app, Key::Down, true);
    }
    assert_eq!(only(&mut app).2, FLOOR_DB, "wanted SHIFT-Down to stop at {FLOOR_DB} dB");
}

#[test]
fn a_shift_press_on_any_edge_removes_the_box() {
    let mut app = open();
    let view = view(&mut app);
    let edges: [(&str, fn(&Outline, View) -> (i32, i32)); 4] = [("top", |edge, _| ((edge.left + edge.right) / 2, edge.top)), ("bottom", |edge, _| ((edge.left + edge.right) / 2, edge.bottom)), ("left", |edge, view| (edge.left, view.middle)), ("right", |edge, view| (edge.right, view.middle))];
    for (what, at) in edges {
        let boxed = drawn(&mut app, view);
        press(&mut app, at(&outline(view, boxed), view), 1, true);
        assert!(ceilings(&mut app).is_empty(), "wanted a SHIFT-press on the box's {what} edge to remove it, got {:?}", ceilings(&mut app));
    }
}

#[test]
fn delete_removes_the_picked_box() {
    let mut app = open();
    let view = view(&mut app);
    drawn(&mut app, view);
    key(&mut app, Key::Delete, false);
    assert!(ceilings(&mut app).is_empty(), "wanted Delete to remove the box just drawn and picked, got {:?}", ceilings(&mut app));
    let boxed = drawn(&mut app, view);
    let edge = outline(view, boxed);
    press(&mut app, (edge.left, view.middle), 1, false);
    key(&mut app, Key::Delete, false);
    assert!(ceilings(&mut app).is_empty(), "wanted Delete to remove a box picked by a press on its edge, got {:?}", ceilings(&mut app));
}

#[test]
fn drawing_a_box_is_one_undo_step_and_redoes() {
    let mut app = open();
    let view = view(&mut app);
    let boxed = drawn(&mut app, view);
    undo(&mut app);
    assert!(ceilings(&mut app).is_empty(), "wanted one undo to take back the whole drawing of the box, got {:?}", ceilings(&mut app));
    redo(&mut app);
    assert!(same(only(&mut app), boxed), "wanted redo to draw the box again, {boxed:?}");
}

#[test]
fn an_edge_drag_and_a_nudge_are_one_undo_step_each_and_redo() {
    let mut app = open();
    let view = view(&mut app);
    let boxed = drawn(&mut app, view);
    let edge = outline(view, boxed);
    let x = (edge.left + edge.right) / 2;
    drag(&mut app, (x, edge.top), (x, above(view, LOWERED)), false);
    let dragged = only(&mut app);
    drag(&mut app, (edge.left, view.middle), (x_at(view, MOVED_FROM), view.middle), false);
    let started = only(&mut app);
    key(&mut app, Key::Up, false);
    let nudged = only(&mut app);
    let steps = [("the nudge", started), ("the start's drag", dragged), ("the top edge's drag", boxed)];
    for (what, wanted) in steps {
        undo(&mut app);
        assert!(same(only(&mut app), wanted), "wanted one undo to take back {what}, leaving {wanted:?}, got {:?}", only(&mut app));
    }
    for (what, wanted) in [("the top edge's drag", dragged), ("the start's drag", started), ("the nudge", nudged)] {
        redo(&mut app);
        assert!(same(only(&mut app), wanted), "wanted one redo to bring back {what}, {wanted:?}, got {:?}", only(&mut app));
    }
}

#[test]
fn removing_a_box_by_shift_press_or_delete_undoes_and_redoes() {
    let mut app = open();
    let view = view(&mut app);
    let boxed = drawn(&mut app, view);
    let edge = outline(view, boxed);
    press(&mut app, ((edge.left + edge.right) / 2, edge.top), 1, true);
    undo(&mut app);
    assert!(same(only(&mut app), boxed), "wanted undo to bring back the box a SHIFT-press removed, {boxed:?}");
    redo(&mut app);
    assert!(ceilings(&mut app).is_empty(), "wanted redo to remove it again, got {:?}", ceilings(&mut app));
    let boxed = drawn(&mut app, view);
    key(&mut app, Key::Delete, false);
    undo(&mut app);
    assert!(same(only(&mut app), boxed), "wanted undo to bring back the box Delete removed, {boxed:?}");
    redo(&mut app);
    assert!(ceilings(&mut app).is_empty(), "wanted redo to delete it again, got {:?}", ceilings(&mut app));
}

#[test]
fn a_drag_on_the_fade_outs_middle_node_bends_it_and_a_double_press_straightens_it() {
    let mut app = open();
    let view = view(&mut app);
    faded(&mut app, "fadeOut");
    let (from, to, bend) = fade(&mut app, "fadeOut");
    assert_eq!(bend, 0.0, "wanted a fresh fade out straight");
    let node = middle_node(&mut app, view);
    lift(&mut app, node, -LIFT);
    let (_, _, dropped) = fade(&mut app, "fadeOut");
    assert!(dropped < 0.0, "wanted a drag down on the fade out's middle node to drop the level sooner, got a bend of {dropped}");
    assert_eq!(fade(&mut app, "fadeOut").0..fade(&mut app, "fadeOut").1, from..to, "wanted the bend to leave the fade out's ends where they were");
    let node = middle_node(&mut app, view);
    press(&mut app, centre(node), 2, false);
    assert_eq!(fade(&mut app, "fadeOut").2, 0.0, "wanted a double-press on the middle node to straighten the fade out");
}

#[test]
fn a_bent_fades_middle_node_sits_on_its_line_and_a_shift_press_straightens_it() {
    let mut app = open();
    let view = view(&mut app);
    faded(&mut app, "fadeIn");
    let straight = middle_node(&mut app, view);
    lift(&mut app, straight, LIFT);
    let (_, _, bend) = fade(&mut app, "fadeIn");
    assert!(bend > 0.0, "wanted a drag up on the fade in's middle node to lift the level sooner, got a bend of {bend}");
    let bent = middle_node(&mut app, view);
    assert!(bent.x == straight.x && bent.y < straight.y, "wanted the middle node to stay halfway along the fade and rise with its bent line, from {straight:?} to {bent:?}");
    press(&mut app, centre(bent), 1, true);
    assert_eq!(fade(&mut app, "fadeIn").2, 0.0, "wanted a SHIFT-press on the middle node to straighten the fade in");
}

#[test]
fn hovering_a_boxs_edges_names_the_part_and_says_what_a_drag_and_shift_press_do() {
    let mut app = open();
    let view = view(&mut app);
    let edge = outline(view, drawn(&mut app, view));
    let x = (edge.left + edge.right) / 2;
    for (what, at) in [("top", (x, edge.top)), ("bottom", (x, edge.bottom))] {
        let fills = hovered(&mut app, at);
        assert!(named(&fills, "CEILING") && !named(&fills, "CEILING START") && !named(&fills, "CEILING END"), "wanted the {what} edge named CEILING while hovered");
        assert!(unsaid(&fills, CEILING_DESC).is_empty() && !shown(&fills, "this", LABEL_SCALE), "wanted the {what} edge to explain: {CEILING_DESC}; words missing {:?}, the edge's \"this\" shown {}", unsaid(&fills, CEILING_DESC), shown(&fills, "this", LABEL_SCALE));
    }
    for (name, at) in [("CEILING START", (edge.left, view.middle)), ("CEILING END", (edge.right, view.middle))] {
        let fills = hovered(&mut app, at);
        assert!(named(&fills, name), "wanted the edge named {name} while hovered");
        assert!(unsaid(&fills, CEILING_EDGE_DESC).is_empty() && !shown(&fills, "loud", LABEL_SCALE), "wanted {name} to explain: {CEILING_EDGE_DESC}; words missing {:?}, the top's \"loud\" shown {}", unsaid(&fills, CEILING_EDGE_DESC), shown(&fills, "loud", LABEL_SCALE));
    }
}

#[test]
fn hovering_the_wave_says_a_shift_drag_boxes_a_ceiling_and_over_a_fade_that_its_middle_node_bends_it() {
    let mut app = open();
    let view = view(&mut app);
    let fills = hovered(&mut app, (x_at(view, MOVED_TO), above(view, REACH)));
    assert!(named(&fills, "SELECT") && unsaid(&fills, SELECT_DESC).is_empty(), "wanted the wave to say: {SELECT_DESC}; words missing {:?}", unsaid(&fills, SELECT_DESC));
    faded(&mut app, "fadeIn");
    let fills = hovered(&mut app, (x_at(view, OVER_FADE.0), above(view, REACH)));
    assert!(named(&fills, "SELECT") && unsaid(&fills, FADE_SELECT_DESC).is_empty(), "wanted the wave over a fade to say: {FADE_SELECT_DESC}; words missing {:?}", unsaid(&fills, FADE_SELECT_DESC));
    let node = middle_node(&mut app, view);
    let fills = hovered(&mut app, centre(node));
    assert!(named(&fills, "FADE IN BEND") && unsaid(&fills, IN_BEND_DESC).is_empty(), "wanted the fade's middle node named FADE IN BEND and to say: {IN_BEND_DESC}; words missing {:?}", unsaid(&fills, IN_BEND_DESC));
}
