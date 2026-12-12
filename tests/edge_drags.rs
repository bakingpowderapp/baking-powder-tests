use bp::app::{App, Event};
use bp::core::Params;
use bp::draw::{Fill, Rect, Tone};
use bp::face::{FRAME, Faced, H, View};
use bp::json::Json;
use bp::project::{Clip, Project, TICKS_PER_BAR};
use bp::ruler;
use support::{CORE_ROW, HEIGHT, WIDTH, centre, clip_block, face_rect, painted, session};

const BORDER: i32 = 8;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const VOL_W: i32 = 28;
const COLUMN_W: i32 = TILE + VOL_W + BORDER;
const HANDLE_H: i32 = 6;
const CELL_INNER_H: i32 = 24;
const RAIL_STEP: i32 = 8;
const SWEEP: usize = 8;
const TEMPO: usize = 6;
const FAST: f64 = 150.0;
const HALF: f32 = 0.5;
const BARS: i32 = 4;
const SUSTAIN: (&str, &str) = ("AMP ENV", "SUSTAIN");
const LIFT: i32 = 6;
const PUSH: f64 = 5.0;
const CARRY: i32 = 60;
const SHOVE: f64 = 60.0;

#[derive(Clone, Copy)]
enum Leg {
    To(i32),
    Push(f64),
}

struct Turn {
    what: &'static str,
    press: fn(&mut App) -> (i32, i32),
    read: fn(&Json) -> f64,
}

struct Case {
    how: &'static str,
    legs: &'static [Leg],
    places: &'static [i32],
    unpushed: i32,
}

const TURNS: [Turn; 6] = [
    Turn { what: "the tempo", press: |app| centre(tempo_button(app)), read: |session| song(session).bpm },
    Turn { what: "the zoom", press: |_| centre(zoom_readout()), read: |session| session.get("beat_w").and_then(Json::as_f64).expect("wanted the zoom in the remembered session") },
    Turn { what: "a track fader", press: |app| centre(fader_handle(&painted(app), tile(), false)), read: |session| f64::from(song(session).tracks[0].gain) },
    Turn { what: "the master fader", press: |app| centre(fader_handle(&painted(app), stage(), true)), read: |session| f64::from(song(session).master.gain) },
    Turn { what: "a send", press: |app| centre(first_send_cell(app)), read: |session| f64::from(song(session).tracks[0].sends[0]) },
    Turn { what: "a face cell", press: sustain_cell, read: |session| song(session).tracks[0].rack[CORE_ROW].travel_of(SUSTAIN.0, SUSTAIN.1).expect("wanted the Core's sustain read") },
];

const CASES: [Case; 5] = [
    Case { how: "dragged with room all round", legs: &[Leg::To(-LIFT), Leg::To(-13), Leg::To(-21)], places: &[-LIFT, -13, -21], unpushed: 0 },
    Case { how: "pushed on up with the pointer stopped at the top", legs: &[Leg::To(-LIFT), Leg::Push(-PUSH), Leg::Push(-PUSH), Leg::Push(-PUSH)], places: &[-LIFT, -11, -16, -21], unpushed: -LIFT },
    Case { how: "pushed on down with the pointer stopped at the bottom", legs: &[Leg::To(LIFT), Leg::Push(PUSH), Leg::Push(PUSH), Leg::Push(PUSH)], places: &[LIFT, 11, 16, 21], unpushed: LIFT },
    Case { how: "pushed up then eased back down, the pointer still stopped", legs: &[Leg::To(-LIFT), Leg::Push(-PUSH), Leg::Push(-PUSH), Leg::Push(-PUSH), Leg::Push(4.0)], places: &[-LIFT, -11, -16, -21, -17], unpushed: -LIFT },
    Case { how: "pushed up, then drawn back off the edge", legs: &[Leg::To(-LIFT), Leg::Push(-PUSH), Leg::Push(-PUSH), Leg::Push(-PUSH), Leg::To(-2)], places: &[-LIFT, -11, -16, -21, -17], unpushed: -2 },
];

fn song(session: &Json) -> Project {
    Project::from_json(session.get("project").expect("wanted the remembered session to hold the project")).expect("wanted the remembered project to read")
}

fn open() -> App {
    let mut project = Project::new();
    project.bpm = FAST;
    project.master.gain = HALF;
    project.tracks[0].gain = HALF;
    project.tracks[0].sends[0] = HALF;
    project.tracks[0].clips.push(Clip { start: 0, length: BARS * TICKS_PER_BAR, label: String::from("take"), notes: Vec::new(), file: None });
    let session = format!("{{\"project\":{},\"automation\":false,\"keyboard\":false,\"palette\":false,\"open\":{CORE_ROW}}}", project.to_json().write());
    let mut app = App::new();
    app.resume(&session);
    painted(&mut app);
    app.take_requests();
    app
}

fn tile() -> Rect {
    Rect::new(0, RAIL, COLUMN_W, TILE)
}

fn stage() -> Rect {
    let top = HEIGHT - (H - 2 * FRAME + BORDER) - BORDER;
    Rect::new(0, top, WIDTH, HEIGHT - top)
}

fn zoom_readout() -> Rect {
    let arrangement_bottom = stage().y - ruler::H - BORDER;
    Rect::new(BORDER, arrangement_bottom + BORDER, COLUMN_W - 2 * BORDER, ruler::H)
}

fn tempo_button(app: &mut App) -> Rect {
    let mut found: Vec<Rect> = Vec::new();
    let mut x = 0;
    while x < WIDTH && found.len() <= TEMPO {
        app.event(Event::Move { x, y: RAIL / 2 });
        x += RAIL_STEP;
        if let Some(rect) = painted(app).iter().find(|fill| fill.tone == Tone::Ink25 && fill.rect.y < RAIL && fill.rect.h >= 30).map(|fill| fill.rect)
            && found.last() != Some(&rect)
        {
            x = x.max(rect.x + rect.w);
            found.push(rect);
        }
    }
    app.event(Event::Leave);
    *found.get(TEMPO).unwrap_or_else(|| panic!("wanted the tempo as the seventh header button, found {} buttons", found.len()))
}

fn fader_handle(fills: &[Fill], within: Rect, wide: bool) -> Rect {
    fills
        .iter()
        .filter(|fill| fill.tone == Tone::Ink100 && fill.rect.h == HANDLE_H && (fill.rect.w > VOL_W) == wide && within.contains(fill.rect.x, fill.rect.y))
        .map(|fill| fill.rect)
        .min_by_key(|rect| rect.y)
        .unwrap_or_else(|| panic!("wanted a {HANDLE_H} px fader handle painted within {}x{} at {},{}", within.w, within.h, within.x, within.y))
}

fn ink25(fills: &[Fill], region: Rect) -> Vec<Rect> {
    fills.iter().filter(|fill| fill.tone == Tone::Ink25 && region.contains(fill.rect.x, fill.rect.y)).map(|fill| fill.rect).collect()
}

fn first_send_cell(app: &mut App) -> Rect {
    app.event(Event::Leave);
    let region = tile();
    let quiet = ink25(&painted(app), region);
    let mut cells: Vec<Rect> = Vec::new();
    for y in (region.y..region.y + region.h).step_by(SWEEP) {
        for x in (region.x..region.x + region.w).step_by(SWEEP) {
            app.event(Event::Move { x, y });
            for rect in ink25(&painted(app), region) {
                if rect.h == CELL_INNER_H && !quiet.contains(&rect) && !cells.contains(&rect) {
                    cells.push(rect);
                }
            }
        }
    }
    app.event(Event::Leave);
    let row = cells.iter().map(|rect| rect.y).min().unwrap_or_else(|| panic!("wanted the send cells to wash under the pointer in the first tile, found no {CELL_INNER_H} px cells"));
    cells.into_iter().filter(|rect| rect.y == row).min_by_key(|rect| rect.x).expect("wanted a leftmost send cell")
}

fn sustain_cell(app: &mut App) -> (i32, i32) {
    let cell = Params::DEFAULT.automated_rect(SUSTAIN.0, SUSTAIN.1, View::default()).expect("wanted the Core's sustain cell on its first view");
    let face = face_rect(&painted(app));
    centre(Rect::new(face.x + cell.x, face.y + cell.y, cell.w, cell.h))
}

fn pushed(turn: &Turn, (x, y): (i32, i32), legs: &[Leg]) -> f64 {
    let mut app = open();
    app.event(Event::Down { x, y, clicks: 1 });
    let mut at = 0;
    for leg in legs {
        let travel = match *leg {
            Leg::To(to) => f64::from(to - std::mem::replace(&mut at, to)),
            Leg::Push(travel) => travel,
        };
        app.event(Event::Drag { x: f64::from(x), y: f64::from(y + at), dx: 0.0, dy: travel });
    }
    app.event(Event::Up { x, y: y + at });
    (turn.read)(&session(&mut app))
}

fn pointed(turn: &Turn, (x, y): (i32, i32), places: &[i32]) -> f64 {
    let mut app = open();
    app.event(Event::Down { x, y, clicks: 1 });
    for place in places {
        app.event(Event::Move { x, y: y + place });
    }
    app.event(Event::Up { x, y: y + places.last().copied().unwrap_or(0) });
    (turn.read)(&session(&mut app))
}

fn clip_start(app: &mut App) -> i32 {
    song(&session(app)).tracks[0].clips[0].start
}

#[test]
fn a_value_drag_turns_by_the_devices_travel_wherever_the_pointer_has_stopped() {
    let mut scout = open();
    let mut failures = Vec::new();
    for turn in &TURNS {
        let at = (turn.press)(&mut scout);
        for case in &CASES {
            let (got, wanted) = (pushed(turn, at, case.legs), pointed(turn, at, case.places));
            if got != wanted {
                failures.push(format!("{} {}: wanted {wanted}, as a pointer free to travel {:?} px gives, got {got}", turn.what, case.how, case.places));
            }
            if case.unpushed != 0 && got == pointed(turn, at, &[case.unpushed]) {
                failures.push(format!("{} {}: wanted the travel made with the pointer stopped to count, got {got}, no more than the pointer's own {} px gives", turn.what, case.how, case.unpushed));
            }
        }
    }
    assert!(failures.is_empty(), "wanted every value drag to follow the device's travel past a stopped pointer and to match a plain drag otherwise: {failures:#?}");
}

#[test]
fn a_clip_follows_the_pointer_and_ignores_travel_made_while_it_is_stopped() {
    let block = clip_block(&painted(&mut open()));
    let (x, y) = centre(block);
    let mut stopped = open();
    stopped.event(Event::Down { x, y, clicks: 1 });
    stopped.event(Event::Drag { x: f64::from(x + CARRY), y: f64::from(y), dx: f64::from(CARRY), dy: 0.0 });
    for _ in 0..3 {
        stopped.event(Event::Drag { x: f64::from(x + CARRY), y: f64::from(y), dx: SHOVE, dy: 0.0 });
    }
    stopped.event(Event::Up { x: x + CARRY, y });
    let mut plain = open();
    plain.event(Event::Down { x, y, clicks: 1 });
    plain.event(Event::Move { x: x + CARRY, y });
    plain.event(Event::Up { x: x + CARRY, y });
    let (got, wanted) = (clip_start(&mut stopped), clip_start(&mut plain));
    assert!(wanted > 0, "wanted the plain drag to carry the clip {CARRY} px along, got it starting at tick {wanted}");
    assert_eq!(got, wanted, "wanted the clip left where the pointer stopped, at tick {wanted}, whatever travel the device reported after, got tick {got}");
}
