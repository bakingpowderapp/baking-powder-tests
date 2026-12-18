use bp::app::{App, Event};
use bp::arp::Arp;
use bp::core::{Params, Wave};
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{CELL, FRAME, H, ICON_PITCH, ICON_STEPS, LABEL_SCALE, PITCH, READOUT_ROWS, READOUT_SCALE, VALUE_SCALE, W, draw_options, drop_panel, option_rect};
use bp::grid::BEAT_W;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Project, Row};
use bp::ruler;
use std::collections::HashSet;
use support::{CORE_ROW, HEIGHT, LEVEL, WIDTH, call, centre, core, face_rect, midi, painted, session};

const FILE_CELL_CENTRE: (i32, i32) = (60, 26);
const OSC_ROW: i32 = 1;
const FIRST_SLOT: i32 = 1;
const SQUARE_SLOT: i32 = 2;
const SLOT: usize = 1;
const PARABOLA: &str = "PARABOLA";
const OPTION_PAD: i32 = 4;
const ICON_W: i32 = (ICON_STEPS - 1) * ICON_PITCH + 1;
const MARKED_BEAT: f64 = 8.0;
const LANE_MIDDLE: i32 = 105;
const SCROLLED: i32 = -300;
const DRAGGED_DOWN: i32 = 60;
const NARROW: i32 = 120;
const LONG: &str = "MMMMMMMMMMMMMMMMMMMMMMMMMMMMMM";
const LEFT_EDGED: [&str; 4] = ["B", "MMMMMMMM", "LE", "HH"];

fn song() -> Project {
    let mut project = Project::new();
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL)];
    project
}

fn open(extra: &str) -> App {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"snap\":\"1/4\",\"selected\":0,\"open\":{CORE_ROW}{extra}}}", song().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.draw(WIDTH, HEIGHT);
}

fn hovered(app: &mut App, (x, y): (i32, i32)) -> Vec<Fill> {
    app.event(Event::Move { x, y });
    painted(app)
}

fn escape(app: &mut App) {
    app.event(Event::Key { key: Key::Escape, shift: false, command: false, repeat: false });
    app.draw(WIDTH, HEIGHT);
}

fn now(app: &mut App) -> Json {
    app.take_requests();
    app.not_remembered();
    app.event(Event::Blur);
    session(app)
}

fn patch(json: &Json) -> Params {
    let project = Project::from_json(json.get("project").expect("wanted the session to hold the project")).expect("wanted the remembered project to read");
    match &project.tracks[0].rack[CORE_ROW] {
        Row::Core(layer) => layer.patch,
        _ => panic!("wanted the Core on row {CORE_ROW}"),
    }
}

fn start_mark(json: &Json) -> f64 {
    json.get("playheadBeat").and_then(Json::as_f64).unwrap_or(0.0)
}

fn auto(json: &Json) -> String {
    String::from(json.get("auto").and_then(Json::as_str).unwrap_or("off"))
}

fn ruler_press(app: &mut App) -> (i32, i32) {
    let strip = painted(app).iter().find(|fill| fill.tone == Tone::Ground && fill.rect.h == ruler::H && fill.rect.w > WIDTH / 2).map(|fill| fill.rect).expect("wanted the ruler's strip painted");
    (strip.x + (MARKED_BEAT * BEAT_W) as i32, strip.y + strip.h / 2)
}

fn wave_cell(face: Rect, column: i32) -> Rect {
    Rect::new(face.x + column * PITCH, face.y + (READOUT_ROWS + OSC_ROW) * PITCH, CELL, CELL)
}

fn offered() -> Vec<&'static str> {
    let shapes = Params::DEFAULT.osc1.shapes;
    Wave::ALL.iter().filter(|wave| **wave == shapes[SLOT] || !shapes.contains(wave)).map(|wave| Wave::LABELS[wave.index()]).collect()
}

fn opened_shapes(app: &mut App) -> (Rect, (i32, i32)) {
    let face = face_rect(&painted(app));
    let slot = wave_cell(face, SQUARE_SLOT);
    click(app, centre(slot));
    click(app, centre(slot));
    let options = offered();
    let local = Rect::new(slot.x - face.x, slot.y - face.y, slot.w, slot.h);
    let panel = drop_panel(local, &options, 0, Rect::new(0, 0, W, H));
    let index = options.iter().position(|option| *option == PARABOLA).expect("wanted PARABOLA offered");
    let (x, y) = centre(option_rect(panel, index));
    (face, (face.x + x, face.y + y))
}

fn spelled(text: &str, x: i32, y: i32, tone: Tone, scale: i32) -> HashSet<(i32, i32, i32, i32)> {
    let mut list = DrawList::new();
    list.text(x, y, text, tone, scale);
    list.fills().iter().map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect()
}

fn written_within(fills: &[Fill], within: Rect, text: &str) -> bool {
    [Tone::Ink100, Tone::Ink75, Tone::Ink50].into_iter().any(|tone| {
        [READOUT_SCALE, VALUE_SCALE].into_iter().any(|scale| {
            let runs = spelled(text, 0, 0, tone, scale);
            let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == tone && within.contains(fill.rect.x, fill.rect.y)).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
            let Some(&(ax, ay, aw, ah)) = runs.iter().min() else {
                return false;
            };
            inked.iter().filter(|&&(_, _, w, h)| (w, h) == (aw, ah)).any(|&(x, y, _, _)| runs.iter().all(|&(rx, ry, rw, rh)| inked.contains(&(rx + x - ax, ry + y - ay, rw, rh))))
        })
    })
}

fn readout(face: Rect) -> Rect {
    Rect::new(face.x, face.y, W, READOUT_ROWS * PITCH)
}

fn inside(fill: &Fill, row: Rect) -> bool {
    fill.rect.x >= row.x && fill.rect.y >= row.y && fill.rect.x + fill.rect.w <= row.x + row.w && fill.rect.y + fill.rect.h <= row.y + row.h
}

fn row_text(fills: &[Fill], row: Rect) -> Vec<Rect> {
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && inside(fill, row)).map(|fill| fill.rect).collect()
}

fn marked(list: &mut DrawList, _: usize, x: i32, y: i32, _: Tone) {
    list.fill(Rect::new(x, y, 1, 1), Tone::Ink25);
}

#[test]
fn a_press_off_an_open_menu_only_closes_it() {
    let mut app = open("");
    let press = ruler_press(&mut app);
    click(&mut app, FILE_CELL_CENTRE);
    click(&mut app, press);
    assert_eq!(start_mark(&now(&mut app)), 0.0, "wanted a ruler press with the File menu open only to close the menu, the start mark left on beat 0");
    click(&mut app, press);
    assert_eq!(start_mark(&now(&mut app)), MARKED_BEAT, "wanted the same press with the menu closed to set the start mark on beat 8");
}

#[test]
fn hover_beneath_an_open_menu_lights_nothing() {
    let mut app = open("");
    app.event(Event::Leave);
    let idle = painted(&mut app);
    assert!(hovered(&mut app, FILE_CELL_CENTRE) != idle, "wanted the File cell to light under the pointer with no list open");
    click(&mut app, FILE_CELL_CENTRE);
    app.event(Event::Leave);
    let open_idle = painted(&mut app);
    assert!(hovered(&mut app, FILE_CELL_CENTRE) == open_idle, "wanted nothing beneath the open File menu, its own cell included, to light under the pointer");
}

#[test]
fn the_wheel_beneath_an_open_menu_scrolls_nothing() {
    let mut app = open("");
    let (x, _) = ruler_press(&mut app);
    let over = (x, LANE_MIDDLE);
    let before = hovered(&mut app, over);
    click(&mut app, FILE_CELL_CENTRE);
    app.event(Event::Move { x: over.0, y: over.1 });
    app.event(Event::Scroll { x: over.0, y: over.1, dx: SCROLLED, dy: 0, notches: None });
    escape(&mut app);
    assert!(hovered(&mut app, over) == before, "wanted the wheel over the lanes with the File menu open to scroll nothing");
    app.event(Event::Scroll { x: over.0, y: over.1, dx: SCROLLED, dy: 0, notches: None });
    assert!(hovered(&mut app, over) != before, "wanted the same wheel with the menu closed to scroll the lanes");
}

#[test]
fn escape_closes_an_open_menu_and_does_nothing_else() {
    let mut app = open(",\"auto\":\"track\"");
    let before = hovered(&mut app, FILE_CELL_CENTRE);
    click(&mut app, FILE_CELL_CENTRE);
    assert!(painted(&mut app) != before, "wanted the File menu drawn once its cell was pressed");
    escape(&mut app);
    assert!(hovered(&mut app, FILE_CELL_CENTRE) == before, "wanted Escape to close the File menu");
    assert_eq!(auto(&now(&mut app)), "track", "wanted the Escape that closed the menu to leave the automation lanes shown");
    escape(&mut app);
    assert_eq!(auto(&now(&mut app)), "off", "wanted a second Escape, with no list open, to hide the automation lanes");
}

#[test]
fn escape_closes_a_face_list_and_its_readout_lets_go_of_the_hovered_option_at_once() {
    let mut app = open("");
    let (face, parabola) = opened_shapes(&mut app);
    let listed = hovered(&mut app, parabola);
    assert!(written_within(&listed, readout(face), PARABOLA), "wanted the readout to show the hovered PARABOLA while the shape list is open");
    escape(&mut app);
    let closed = painted(&mut app);
    assert!(!written_within(&closed, readout(face), PARABOLA), "wanted the readout to stop showing PARABOLA the moment Escape closed the list, before the pointer moves");
    assert!(!written_within(&closed, face, PARABOLA), "wanted the shape list gone after Escape");
    assert_eq!(patch(&now(&mut app)).osc1.shapes, Params::DEFAULT.osc1.shapes, "wanted Escape to choose nothing");
}

#[test]
fn a_drag_on_a_cell_beneath_an_open_face_list_only_closes_it() {
    let mut app = open("");
    let (face, _) = opened_shapes(&mut app);
    let (x, y) = centre(wave_cell(face, FIRST_SLOT));
    let drag = |app: &mut App| {
        app.event(Event::Move { x, y });
        app.event(Event::Down { x, y, clicks: 1 });
        app.event(Event::Move { x, y: y + DRAGGED_DOWN });
        app.event(Event::Up { x, y: y + DRAGGED_DOWN });
        app.draw(WIDTH, HEIGHT);
    };
    drag(&mut app);
    assert_eq!(patch(&now(&mut app)).osc1.levels, Params::DEFAULT.osc1.levels, "wanted a drag on WAVE 1 with the shape list open only to close the list");
    assert!(!written_within(&painted(&mut app), face, PARABOLA), "wanted the shape list closed by the press beside it");
    drag(&mut app);
    assert!(patch(&now(&mut app)).osc1.levels[0] < Params::DEFAULT.osc1.levels[0], "wanted the same drag with the list closed to lower WAVE 1");
}

#[test]
fn an_agents_write_that_leaves_the_row_as_it_was_keeps_its_face_list_open() {
    let mut app = open("");
    let (_, parabola) = opened_shapes(&mut app);
    let reply = call(&mut app, "write", r#"{"path":"tracks/1/gain","value":0.5}"#);
    assert!(!reply.failed, "wanted the other track's gain written, got {}", reply.text);
    click(&mut app, parabola);
    assert_eq!(patch(&now(&mut app)).osc1.shapes[SLOT], Wave::Parabola, "wanted the shape list still open after the agent's write elsewhere, so PARABOLA is picked");
}

#[test]
fn an_agents_write_that_changes_the_row_closes_its_face_list() {
    let mut app = open("");
    let (face, parabola) = opened_shapes(&mut app);
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/{CORE_ROW}/level","value":0.5}}"#));
    assert!(!reply.failed, "wanted the Core's level written, got {}", reply.text);
    assert!(!written_within(&painted(&mut app), face, PARABOLA), "wanted the shape list closed once the agent changed its row");
    click(&mut app, parabola);
    assert_eq!(patch(&now(&mut app)).osc1.shapes[SLOT], Params::DEFAULT.osc1.shapes[SLOT], "wanted no shape picked from a closed list");
}

#[test]
fn option_text_starts_at_one_left_edge_four_pixels_in_or_after_the_icon() {
    let popup = drop_panel(Rect::new(0, 0, CELL, CELL), &LEFT_EDGED, ICON_W, Rect::new(0, 0, W, H));
    for (icon, lead) in [(None, OPTION_PAD), (Some(marked as fn(&mut DrawList, usize, i32, i32, Tone)), OPTION_PAD + ICON_W + OPTION_PAD)] {
        let mut list = DrawList::new();
        draw_options(&mut list, popup, &LEFT_EDGED, None, None, None, icon);
        for (index, option) in LEFT_EDGED.iter().enumerate() {
            let row = option_rect(popup, index);
            let left = row_text(list.fills(), row).iter().map(|rect| rect.x).min();
            assert_eq!(left, Some(row.x + lead), "wanted {option} to start {lead} pixels into its row, with icon {}", icon.is_some());
        }
    }
}

#[test]
fn an_option_too_wide_for_its_list_is_cut_with_an_ellipsis_inside_the_frame() {
    let options = [LONG, "B"];
    let popup = drop_panel(Rect::new(0, 0, CELL, CELL), &options, 0, Rect::new(0, 0, NARROW, H));
    let mut list = DrawList::new();
    draw_options(&mut list, popup, &options, None, None, None, None);
    let right = popup.rect.x + popup.rect.w - FRAME;
    let row = option_rect(popup, 0);
    let drawn = row_text(list.fills(), row);
    assert!(drawn.iter().all(|rect| rect.x + rect.w <= right), "wanted the long option kept inside the list's right frame at x {right}");
    let top = drawn.iter().map(|rect| rect.y).min().expect("wanted the long option drawn");
    let inked: HashSet<(i32, i32, i32, i32)> = drawn.iter().map(|rect| (rect.x, rect.y, rect.w, rect.h)).collect();
    let cut = (1..LONG.len()).find(|&kept| spelled(&format!("{}…", &LONG[..kept]), row.x + OPTION_PAD, top, Tone::Ink100, LABEL_SCALE) == inked);
    assert!(cut.is_some(), "wanted the long option drawn as its first letters and a trailing ellipsis from the one left edge");
    let short = option_rect(popup, 1);
    let shown: HashSet<(i32, i32, i32, i32)> = row_text(list.fills(), short).iter().map(|rect| (rect.x, rect.y, rect.w, rect.h)).collect();
    let short_top = shown.iter().map(|&(_, y, _, _)| y).min().expect("wanted B drawn");
    assert_eq!(shown, spelled("B", short.x + OPTION_PAD, short_top, Tone::Ink100, LABEL_SCALE), "wanted an option that fits drawn whole from the same left edge");
}
