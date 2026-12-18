use bp::app::{App, Event};
use bp::draw::{Fill, Rect, Tone};
use bp::grid::BEAT_W;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Aim, Clip, Curve, LONGEST_TICKS, Node, Project, TICKS_PER_BEAT};
use bp::ruler;
use support::{CHORD, CORE_ROW, HEIGHT, WIDTH, painted, remembered, session};

const BEAT: i32 = TICKS_PER_BEAT;
const FIRM_END: &str = "firmEndBeat";
const LEAVE: i32 = 60;
const NEAR: i32 = 20;
const PAST_THE_WINDOW: i32 = 400;
const MARK_W: i32 = 14;
const MARK_ROW_H: i32 = 2;
const RAIL: i32 = 45;
const BORDER: i32 = 8;
const LOOPED: &str = ",\"playheadBeat\":20,\"loopStartBeat\":8,\"loopEndBeat\":24";
const MARKED: &str = ",\"playheadBeat\":4";

fn open(project: &Project, marks: &str) -> App {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"snap\":\"1/4\"{marks}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn ended(beat: i32) -> Project {
    let mut project = Project::new();
    project.firm_end = Some(beat * BEAT);
    project
}

fn clipped() -> Project {
    let mut project = Project::new();
    project.tracks[0].clips.push(Clip::chord(4 * BEAT, String::new(), &CHORD));
    project
}

fn material() -> Project {
    let mut project = clipped();
    let nodes = vec![Node { tick: 0, travel: 0.0, bend: 0.0 }, Node { tick: 10 * BEAT, travel: 1.0, bend: 0.0 }];
    project.tracks[0].automation.curves.push(Curve { aim: Aim::knob(CORE_ROW, "OSC 1", "LEVEL"), lfo: None, steps: 0, nodes });
    project
}

fn with_root(project: &Project, key: &str, value: Json) -> Json {
    let Json::Object(mut fields) = project.to_json() else {
        panic!("wanted the project written as an object");
    };
    fields.retain(|(known, _)| known != key);
    fields.push((String::from(key), value));
    Json::Object(fields)
}

fn read_end(json: &Json) -> Option<i32> {
    Project::from_json(json).expect("wanted the project to read").firm_end
}

fn strip(app: &mut App) -> Rect {
    painted(app).iter().find(|fill| fill.tone == Tone::Ground && fill.rect.h == ruler::H && fill.rect.w > WIDTH / 2).map(|fill| fill.rect).expect("wanted the ruler's strip painted")
}

fn at(strip: Rect, beat: f64) -> i32 {
    strip.x + (beat * BEAT_W).floor() as i32
}

fn middle(strip: Rect) -> i32 {
    strip.y + strip.h / 2
}

fn right_press(app: &mut App, x: i32, y: i32) {
    app.event(Event::Move { x, y });
    app.event(Event::RightDown { x, y });
}

fn firmed(app: &mut App) -> Option<i32> {
    remembered(app).firm_end
}

fn set_by_hand(app: &mut App, strip: Rect, moves: &[(f64, i32)]) {
    let y = middle(strip);
    let (first, rest) = moves.split_first().expect("wanted a press");
    right_press(app, at(strip, first.0), y + first.1);
    for (beat, dy) in rest {
        app.event(Event::Move { x: at(strip, *beat), y: y + dy });
    }
    let (beat, dy) = moves.last().expect("wanted a release point");
    app.event(Event::Up { x: at(strip, *beat), y: y + dy });
}

fn undo(app: &mut App, shift: bool) {
    app.event(Event::Key { key: Key::Char('z'), shift, command: true, repeat: false });
}

fn marks(app: &mut App) -> (Option<f64>, Option<f64>, Option<f64>) {
    let session = session(app);
    let beat = |key: &str| session.get(key).and_then(Json::as_f64);
    (beat("playheadBeat"), beat("loopStartBeat"), beat("loopEndBeat"))
}

fn end_mark(fills: &[Fill], strip: Rect, tone: Tone) -> Option<Rect> {
    fills.iter().find(|fill| fill.tone == tone && fill.rect.y == strip.y && fill.rect.w == MARK_W && fill.rect.h == MARK_ROW_H).map(|fill| fill.rect)
}

fn mark_for(strip: Rect, beat: i32, scroll: i32) -> Rect {
    let x = strip.x + (f64::from(beat) * BEAT_W).round() as i32 - scroll;
    Rect::new(x + MARK_ROW_H / 2 - MARK_W / 2, strip.y, MARK_W, MARK_ROW_H)
}

#[test]
fn firm_end_beat_sits_at_the_project_root_in_beats_with_zero_or_absent_meaning_none() {
    let written = ended(16).to_json();
    assert_eq!(written.get(FIRM_END).and_then(Json::as_f64), Some(16.0), "wanted a firm end at beat 16 written as firmEndBeat 16 at the project's root, got {:?}", written.get(FIRM_END));
    assert_eq!(read_end(&written), Some(16 * BEAT), "wanted firmEndBeat 16 read back as 16 beats");
    let bare = Project::new();
    let none = bare.to_json();
    assert!(none.get(FIRM_END).is_none_or(|beat| beat.as_f64() == Some(0.0)), "wanted a song with no firm end to write firmEndBeat absent or 0, got {:?}", none.get(FIRM_END));
    assert_eq!(read_end(&none), None, "wanted firmEndBeat absent to read as no firm end");
    assert_eq!(read_end(&with_root(&bare, FIRM_END, Json::Number(0.0))), None, "wanted firmEndBeat 0 to read as no firm end");
    assert_eq!(read_end(&with_root(&bare, FIRM_END, Json::Number(12.5))), Some(12 * BEAT + BEAT / 2), "wanted firmEndBeat 12.5 read as twelve and a half beats");
}

#[test]
fn end_is_the_firm_end_or_the_last_clip_end_reach_takes_automation_and_limit_is_the_firm_end_or_the_longest_song() {
    let mut project = material();
    assert!(!project.has_firm_end(), "wanted no firm end on a song that sets none");
    assert_eq!(project.end(), 8 * BEAT, "wanted end, with no firm end, at the last clip's end, beat 8");
    assert_eq!(project.reach(), 10 * BEAT, "wanted reach at the automation node on beat 10, past the last clip end");
    assert_eq!(project.limit(), LONGEST_TICKS, "wanted limit, with no firm end, at the longest song");
    project.firm_end = Some(32 * BEAT);
    assert!(project.has_firm_end(), "wanted the firm end known once set");
    assert_eq!((project.end(), project.reach(), project.limit()), (32 * BEAT, 10 * BEAT, 32 * BEAT), "wanted end and limit at the firm end on beat 32 and reach still at the material on beat 10");
}

#[test]
fn a_song_read_with_its_firm_end_left_of_its_material_is_raised_to_the_last_clip_end_or_automation_node() {
    assert_eq!(read_end(&with_root(&clipped(), FIRM_END, Json::Number(6.0))), Some(8 * BEAT), "wanted firmEndBeat 6 under a clip ending on beat 8 raised to beat 8");
    assert_eq!(read_end(&with_root(&material(), FIRM_END, Json::Number(6.0))), Some(10 * BEAT), "wanted firmEndBeat 6 under an automation node on beat 10 raised to beat 10");
    assert_eq!(read_end(&with_root(&material(), FIRM_END, Json::Number(12.0))), Some(12 * BEAT), "wanted firmEndBeat 12, right of all the material, kept");
}

#[test]
fn a_right_press_on_the_ruler_sets_the_firm_end_at_the_snap_cell_under_the_pointer() {
    let mut app = open(&Project::new(), "");
    let strip = strip(&mut app);
    set_by_hand(&mut app, strip, &[(12.5, 0)]);
    assert_eq!(firmed(&mut app), Some(13 * BEAT), "wanted a right press inside the quarter cell from beat 12 to 13 to end the song where that cell ends, beat 13");
}

#[test]
fn dragging_the_firm_end_moves_it_along_the_rulers_row_but_never_left_of_the_material_nor_onto_beat_zero() {
    let mut app = open(&Project::new(), "");
    let strip = strip(&mut app);
    set_by_hand(&mut app, strip, &[(12.5, 0), (30.5, NEAR)]);
    assert_eq!(firmed(&mut app), Some(31 * BEAT), "wanted the firm end dragged into the blank past it, just off the ruler but inside its zone, to land on beat 31");
    set_by_hand(&mut app, strip, &[(12.5, 0), (0.25, 0)]);
    assert_eq!(firmed(&mut app), Some(BEAT), "wanted the firm end dragged to the song's start held one snap step in, on beat 1, never on beat 0");
    let mut app = open(&material(), "");
    set_by_hand(&mut app, strip, &[(20.5, 0), (2.5, 0)]);
    assert_eq!(firmed(&mut app), Some(10 * BEAT), "wanted the firm end dragged left of the clip ending on beat 8 and the node on beat 10 held at the node, beat 10");
}

#[test]
fn leaving_the_rulers_zone_upward_or_downward_lifts_the_firm_end_away_and_coming_back_restores_it() {
    for (way, dy) in [("upward", -LEAVE), ("downward", LEAVE)] {
        let mut app = open(&ended(16), "");
        let strip = strip(&mut app);
        let y = middle(strip);
        right_press(&mut app, at(strip, 20.5), y);
        app.event(Event::Move { x: at(strip, 20.5), y: y + dy });
        let fills = painted(&mut app);
        assert!(end_mark(&fills, strip, Tone::Ink25).is_some() && end_mark(&fills, strip, Tone::Ink100).is_none(), "wanted the hanging end mark faded to Ink25 while it leaves {way}");
        app.event(Event::Up { x: at(strip, 20.5), y: y + dy });
        assert_eq!(firmed(&mut app), None, "wanted the firm end gone once dragged out of the ruler's zone {way} and let go");
        let mut app = open(&ended(16), "");
        right_press(&mut app, at(strip, 20.5), y);
        app.event(Event::Move { x: at(strip, 20.5), y: y + dy });
        app.event(Event::Move { x: at(strip, 24.5), y });
        let fills = painted(&mut app);
        assert!(end_mark(&fills, strip, Tone::Ink100).is_some() && end_mark(&fills, strip, Tone::Ink25).is_none(), "wanted the end mark solid again once dragged back into the zone from {way}");
        app.event(Event::Up { x: at(strip, 24.5), y });
        assert_eq!(firmed(&mut app), Some(25 * BEAT), "wanted the firm end restored where it came back, beat 25, after leaving {way}");
    }
}

#[test]
fn a_sideways_overshoot_holds_the_firm_end_at_the_beat_under_the_lane_areas_edge() {
    let mut app = open(&Project::new(), "");
    let strip = strip(&mut app);
    let y = middle(strip);
    right_press(&mut app, at(strip, 12.5), y);
    app.event(Event::Move { x: WIDTH + PAST_THE_WINDOW, y });
    app.event(Event::Up { x: WIDTH + PAST_THE_WINDOW, y });
    let last = (f64::from(strip.w - 1) / BEAT_W).floor() as i32 + 1;
    assert_eq!(firmed(&mut app), Some(last * BEAT), "wanted a drag far past the right edge to hold the firm end at the end of the cell under the edge, beat {last}, rather than lift it");
    right_press(&mut app, at(strip, 12.5), y);
    app.event(Event::Move { x: -PAST_THE_WINDOW, y });
    app.event(Event::Up { x: -PAST_THE_WINDOW, y });
    assert_eq!(firmed(&mut app), Some(BEAT), "wanted a drag far past the left edge to hold the firm end at the cell under the edge, ending on beat 1, rather than lift it");
}

#[test]
fn one_firm_end_gesture_is_one_undo_step() {
    let mut app = open(&Project::new(), "");
    let strip = strip(&mut app);
    set_by_hand(&mut app, strip, &[(12.5, 0), (16.5, 0), (20.5, NEAR), (24.5, 0)]);
    assert_eq!(firmed(&mut app), Some(25 * BEAT), "wanted the gesture to end the song on beat 25");
    undo(&mut app, false);
    assert_eq!(firmed(&mut app), None, "wanted one undo to take the whole gesture back to no firm end, not to a beat it passed");
    undo(&mut app, true);
    assert_eq!(firmed(&mut app), Some(25 * BEAT), "wanted one redo to bring the gesture's end back, beat 25");
    let mut app = open(&ended(32), "");
    set_by_hand(&mut app, strip, &[(12.5, 0), (8.5, 0), (20.5, 0)]);
    undo(&mut app, false);
    assert_eq!(firmed(&mut app), Some(32 * BEAT), "wanted one undo of a moved firm end to put it back on beat 32");
}

#[test]
fn setting_the_firm_end_trims_the_loop_to_it_and_pulls_the_start_mark_back_before_it() {
    let mut app = open(&Project::new(), LOOPED);
    let strip = strip(&mut app);
    set_by_hand(&mut app, strip, &[(15.5, 0)]);
    assert_eq!(marks(&mut app), (Some(15.0), Some(8.0), Some(16.0)), "wanted the loop from beat 8 to 24 trimmed to end on the firm end, beat 16, and the start mark on beat 20 pulled back to the last grid line before it, beat 15");
    let mut app = open(&Project::new(), LOOPED);
    set_by_hand(&mut app, strip, &[(6.5, 0)]);
    assert_eq!(marks(&mut app), (Some(6.0), None, None), "wanted the loop gone once the firm end, beat 7, falls before its start on beat 8, and the start mark on the last grid line before the end, beat 6");
    undo(&mut app, false);
    assert_eq!(marks(&mut app), (Some(20.0), Some(8.0), Some(24.0)), "wanted the undo of the firm end to bring the loop and the start mark back");
}

fn past_beat(app: &mut App, strip: Rect, beat: i32) -> Vec<Fill> {
    let right = strip.x + (f64::from(beat) * BEAT_W).round() as i32 + ruler::MARK_REACH;
    app.event(Event::Move { x: at(strip, f64::from(beat) + 8.5), y: middle(strip) });
    let inside = |rect: Rect| rect.x >= right && rect.x + rect.w <= WIDTH - BORDER && rect.y >= RAIL + BORDER && rect.y < strip.y + strip.h && rect.w > 0 && rect.h > 0;
    painted(app).into_iter().filter(|fill| fill.tone != Tone::Ground && inside(fill.rect)).collect()
}

#[test]
fn nothing_is_drawn_right_of_the_firm_end_in_the_ruler_or_the_lanes() {
    let mut open_ended = open(&Project::new(), "");
    let strip = strip(&mut open_ended);
    assert!(!past_beat(&mut open_ended, strip, 16).is_empty(), "wanted lane lines and bar numbers painted past beat 16 in a song with no firm end");
    let mut app = open(&ended(16), "");
    let past = past_beat(&mut app, strip, 16);
    assert!(past.is_empty(), "wanted nothing but the ground painted in the lanes and ruler right of the firm end's mark on beat 16, with the pointer hovering the ruler past it, got {past:?}");
}

#[test]
fn a_press_on_the_ruler_right_of_the_firm_end_does_nothing_while_one_before_it_moves_the_start_mark() {
    let mut app = open(&ended(16), MARKED);
    let strip = strip(&mut app);
    let y = middle(strip);
    for clicks in [1, 2] {
        app.event(Event::Move { x: at(strip, 20.5), y });
        app.event(Event::Down { x: at(strip, 20.5), y, clicks });
        app.event(Event::Up { x: at(strip, 20.5), y });
    }
    assert_eq!(marks(&mut app), (Some(4.0), None, None), "wanted a click and a double-click on the ruler past the firm end to leave the start mark on beat 4 and draw no loop");
    app.event(Event::Move { x: at(strip, 10.5), y });
    app.event(Event::Down { x: at(strip, 10.5), y, clicks: 1 });
    app.event(Event::Up { x: at(strip, 10.5), y });
    assert_eq!(marks(&mut app).0, Some(10.0), "wanted a click before the firm end to move the start mark to beat 10");
}

#[test]
fn horizontal_scroll_stops_where_the_firm_ends_mark_meets_the_rulers_right_edge() {
    let mut app = open(&ended(200), "");
    let strip = strip(&mut app);
    let y = middle(strip);
    app.event(Event::Scroll { x: at(strip, 4.5), y, dx: -1_000_000, dy: 0, notches: None });
    let scroll = (200.0 * BEAT_W).round() as i32 + ruler::MARK_REACH - strip.w;
    let wanted = mark_for(strip, 200, scroll);
    assert_eq!(wanted.x + wanted.w, strip.x + strip.w, "wanted the furthest scroll to bring the mark's widest row flush with the ruler's right edge");
    let got = end_mark(&painted(&mut app), strip, Tone::Ink100);
    assert_eq!(got, Some(wanted), "wanted a wheel far to the right to stop with the firm end's mark meeting the ruler's right edge at {wanted:?}");
    app.event(Event::Scroll { x: at(strip, 4.5), y, dx: -1_000_000, dy: 0, notches: None });
    assert_eq!(end_mark(&painted(&mut app), strip, Tone::Ink100), Some(wanted), "wanted a second wheel to scroll no further");
}
