use bp::app::App;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{FRAME, Face, Faced, H, PITCH, READOUT_ROWS, Turn, View, W};
use bp::fx::params::{Gate, LookaheadCurve, Space, Utility};
use bp::fx::{Kind, Params, Picture, Readings, Slot};
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{DEFAULT_BPM, Project, Track};
use bp::spectrum::CURVE;
use std::collections::{BTreeMap, HashSet};
use support::{call, effect, fixed_ids};

const VIEW: View = View { page: 0, tray: None };
const ACROSS: i32 = 4;
const SQUARE_ROWS: i32 = 4;
const UTILITY_READOUT_ROWS: i32 = 4;
const UNHEARD: &str = "Kept, but not heard:";
const HIDDEN: &str = "hidden by their rows' faces";
const ROW: &str = "tracks/0/rack/0";

const GATE_SQUARES: [&[&str]; 8] = [&["SOURCE", "TAP"], &["THRESHOLD", "FLIP"], &["RETURN"], &["FLOOR"], &["ATTACK"], &["HOLD"], &["RELEASE"], &["LOOKAHEAD"]];
const SPACE_SQUARES: [&[&str]; 8] = [&["SOURCE", "TAP"], &["LOW"], &["HIGH"], &["DEPTH"], &["Q"], &["ATTACK"], &["RECOVERY"], &["LISTEN"]];
const UTILITY_SQUARES: [&[&str]; 12] = [&["GAIN"], &["PAN"], &["SWAP L/R"], &["WIDTH", "PLAIN WIDTH"], &["LIMIT"], &["CEILING", "HARD CLIP"], &["LOOKAHEAD", "LOOKAHEAD CURVE"], &["TRUE PEAK"], &["RELEASE"], &["HOLD"], &["TAIL"], &["SHARE"]];

const CLIP_REFUSED: [&str; 7] = ["RELEASE", "HOLD", "TAIL", "SHARE", "LOOKAHEAD", "LOOKAHEAD CURVE", "TRUE PEAK"];
const CLIP_REFUSED_KEYS: [&str; 7] = ["releaseMs", "holdMs", "tailMs", "tailShare", "lookaheadMs", "lookaheadCurve", "truePeak"];
const NAMED_OVER_OFF: [(&str, &str); 6] = [("RELEASE", "RELEASE"), ("HOLD", "HOLD"), ("TAIL", "TAIL"), ("SHARE", "SHARE"), ("TRUE PEAK", "TRUE PK"), ("LOOKAHEAD", "LOOK")];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Third {
    Left,
    Middle,
    Right,
}

type Areas = BTreeMap<usize, Rect>;

fn gate() -> Slot {
    let mut gate = Gate::DEFAULT;
    gate.signal.source = 1.0;
    Slot { params: Params::Gate(gate), ..Slot::new(Kind::Gate) }
}

fn space() -> Slot {
    let mut space = Space::DEFAULT;
    space.signal.source = 1.0;
    Slot { params: Params::Space(space), ..Slot::new(Kind::Space) }
}

fn utility(utility: Utility) -> Slot {
    Slot { params: Params::Utility(utility), ..Slot::new(Kind::Utility) }
}

fn limiting() -> Utility {
    Utility { limit: true, ..Utility::DEFAULT }
}

fn clipping() -> Utility {
    Utility { limit: true, hard: true, release_db_per_s: 20.0, hold_ms: 12.0, tail_ms: 300.0, tail_share: 0.4, lookahead_ms: 4.0, lookahead_curve: LookaheadCurve::Smooth, true_peak: true, ..Utility::DEFAULT }
}

fn cell_of(slot: &Slot, name: &str) -> usize {
    (0..64).find(|&cell| slot.setting_of(cell).is_some_and(|(_, n, _)| n == name)).unwrap_or_else(|| panic!("wanted a {name} cell on {}'s face", slot.kind().label()))
}

fn value_of(slot: &Slot, name: &str) -> f64 {
    slot.setting_of(cell_of(slot, name)).map(|setting| setting.2).unwrap_or_else(|| panic!("wanted {name}'s setting"))
}

fn areas(slot: &Slot) -> Areas {
    let mut found: BTreeMap<usize, (i32, i32, i32, i32)> = BTreeMap::new();
    for y in 0..H {
        for x in 0..W {
            if let Some(cell) = slot.index_at(x, y, VIEW) {
                let edges = found.entry(cell).or_insert((x, y, x, y));
                *edges = (edges.0.min(x), edges.1.min(y), edges.2.max(x), edges.3.max(y));
            }
        }
    }
    found.into_iter().map(|(cell, (left, top, right, bottom))| (cell, Rect::new(left, top, right - left + 1, bottom - top + 1))).collect()
}

fn square(readout_rows: i32, at: usize) -> Rect {
    let (row, column) = (at as i32 / ACROSS, at as i32 % ACROSS);
    Rect::new(column * SQUARE_ROWS * PITCH, (readout_rows + row * SQUARE_ROWS) * PITCH, SQUARE_ROWS * PITCH + FRAME, SQUARE_ROWS * PITCH + FRAME)
}

fn inside(area: Rect, outer: Rect) -> bool {
    area.x >= outer.x && area.y >= outer.y && area.x + area.w <= outer.x + outer.w && area.y + area.h <= outer.y + outer.h
}

fn centre(area: Rect) -> (i32, i32) {
    (area.x + area.w / 2, area.y + area.h / 2)
}

fn assert_grid(slot: &Slot, readout_rows: i32, squares: &[&[&str]]) {
    let label = slot.kind().label();
    let areas = areas(slot);
    for (at, names) in squares.iter().enumerate() {
        let outer = square(readout_rows, at);
        let held: Vec<Rect> = names.iter().map(|name| *areas.get(&cell_of(slot, name)).unwrap_or_else(|| panic!("wanted {label}'s {name} shown on its face"))).collect();
        for (name, area) in names.iter().zip(&held) {
            assert!(inside(*area, outer), "wanted {label}'s {name} in square {} of {}, {outer:?}, got {area:?}", at + 1, squares.len());
        }
        let covered = held.iter().any(|area| area.contains(centre(outer).0, centre(outer).1) || area.w * 2 > outer.w);
        assert!(covered, "wanted {label}'s square {} filled by {names:?}, got {held:?}", at + 1);
        if let [main, strip] = held[..] {
            assert!(main.y < strip.y && strip.y + strip.h >= outer.y + outer.h - FRAME - 1, "wanted {label}'s {} over {} in square {}, the strip along its foot, got {main:?} and {strip:?}", names[0], names[1], at + 1);
        }
    }
    let laid: usize = squares.iter().map(|names| names.len()).sum();
    assert_eq!(areas.len(), laid, "wanted {label}'s face to show those {laid} cells alone, got {} cells", areas.len());
}

fn at(area: Rect, third: Third) -> (i32, i32) {
    let x = match third {
        Third::Left => area.x + area.w / 6,
        Third::Middle => area.x + area.w / 2,
        Third::Right => area.x + area.w - 1 - area.w / 6,
    };
    (x, area.y + area.h / 2)
}

fn pressed(slot: &mut Slot, face: &mut Face, (x, y): (i32, i32)) -> bool {
    let drawn = *slot;
    let down = slot.down(face, x, y, DEFAULT_BPM, &drawn);
    slot.up(face, x, y);
    down
}

fn taken_inputs(slot: &Slot, cell: usize) -> Vec<String> {
    let area = *areas(slot).get(&cell).unwrap_or_else(|| panic!("wanted cell {cell} shown"));
    let mut taken = Vec::new();
    for third in [Third::Left, Third::Middle, Third::Right] {
        let point = at(area, third);
        let mut tried = *slot;
        let mut face = Face::new();
        if pressed(&mut tried, &mut face, point) || tried != *slot || face.panel_open() {
            taken.push(format!("a press on the {third:?} third"));
        }
        let mut tried = *slot;
        if tried.wheel(&mut Face::new(), point.0, point.1, Turn::Notches(1), false, DEFAULT_BPM, slot) || tried.wheel(&mut Face::new(), point.0, point.1, Turn::Notches(-1), false, DEFAULT_BPM, slot) || tried != *slot {
            taken.push(format!("a wheel on the {third:?} third"));
        }
        if slot.armable_at(point.0, point.1, VIEW).is_some() {
            taken.push(format!("an arm on the {third:?} third"));
        }
    }
    for direction in [1, -1] {
        let mut tried = *slot;
        let mut face = Face::new();
        face.pick(cell);
        if tried.nudge(&mut face, direction, false, DEFAULT_BPM, slot) || tried != *slot {
            taken.push(format!("a step of {direction}"));
        }
    }
    let mut tried = *slot;
    if tried.restore(cell, slot).is_some() || tried != *slot {
        taken.push(String::from("a reset"));
    }
    let mut face = Face::new().keyed();
    face.pick(cell);
    if slot.begin(&mut face, Some('1')) {
        taken.push(String::from("a typed value"));
    }
    taken
}

fn drawn(slot: &Slot) -> Vec<Fill> {
    let mut list = DrawList::new();
    slot.draw(&Face::new(), &mut list, &Picture::new(), Readings { gauge: 0.0, deepest: 0.0, signal: f32::NEG_INFINITY, strips: Default::default(), spectrum: None, cuts: [0.0; CURVE] });
    list.fills().to_vec()
}

fn written_in(fills: &[Fill], text: &str, within: Rect) -> bool {
    let inked: HashSet<(i32, i32, i32, i32, u8)> = fills.iter().filter(|fill| fill.tone != Tone::Ground).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h, fill.tone as u8)).collect();
    (1..=8).any(|scale| {
        let mut list = DrawList::new();
        list.text(0, 0, text, Tone::Ink100, scale);
        let runs: Vec<Rect> = list.fills().iter().map(|fill| fill.rect).collect();
        let Some(&anchor) = runs.first() else {
            return false;
        };
        inked.iter().filter(|&&(x, y, w, h, _)| (w, h) == (anchor.w, anchor.h) && within.contains(x, y)).any(|&(x, y, _, _, tone)| {
            runs.iter().all(|run| {
                let moved = Rect::new(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h);
                within.intersect(moved) == moved && inked.contains(&(moved.x, moved.y, moved.w, moved.h, tone))
            })
        })
    })
}

fn assert_strip_steps(slot: Slot, name: &str, words: [&str; 2]) {
    let label = slot.kind().label();
    let cell = cell_of(&slot, name);
    let area = areas(&slot)[&cell];
    let start = value_of(&slot, name);
    assert_eq!(start, 0.0, "wanted {label}'s {name} to start at its first word");
    assert!(written_in(&drawn(&slot), words[0], area), "wanted {label}'s {name} strip to read {}", words[0]);
    let mut stuck = slot;
    assert!(!pressed(&mut stuck, &mut Face::new(), at(area, Third::Left)), "wanted a press on the left third of {label}'s {name} at {} refused, no wrap", words[0]);
    assert_eq!(value_of(&stuck, name), 0.0, "wanted {label}'s {name} left at {} by a press past its first word", words[0]);
    let mut opened = slot;
    let mut face = Face::new();
    pressed(&mut opened, &mut face, at(area, Third::Middle));
    assert!(face.panel_open() && value_of(&opened, name) == 0.0, "wanted a press in the middle of {label}'s {name} to open its list and leave it at {}", words[0]);
    let mut stepped = slot;
    assert!(pressed(&mut stepped, &mut Face::new(), at(area, Third::Right)), "wanted a press on the right third of {label}'s {name} to step it");
    assert_eq!(value_of(&stepped, name), 1.0, "wanted {label}'s {name} stepped to {}", words[1]);
    assert!(written_in(&drawn(&stepped), words[1], area), "wanted {label}'s {name} strip to read {} once stepped", words[1]);
    let mut stuck = stepped;
    assert!(!pressed(&mut stuck, &mut Face::new(), at(area, Third::Right)), "wanted a press on the right third of {label}'s {name} at {} refused, no wrap", words[1]);
    assert_eq!(value_of(&stuck, name), 1.0, "wanted {label}'s {name} left at {} by a press past its last word", words[1]);
    let mut back = stepped;
    assert!(pressed(&mut back, &mut Face::new(), at(area, Third::Left)), "wanted a press on the left third of {label}'s {name} to step it back");
    assert_eq!(value_of(&back, name), 0.0, "wanted {label}'s {name} stepped back to {}", words[0]);
}

fn opened() -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility)], ..Track::audio() }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn write(app: &mut App, path: &str, value: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#))
}

fn taken(app: &mut App, path: &str, value: &str) -> String {
    let reply = write(app, path, value);
    assert!(!reply.failed, "wanted {value} written at {path}, got {}", reply.text);
    reply.text
}

fn unheard(reply: &str) -> Vec<&str> {
    reply.lines().skip_while(|line| *line != UNHEARD).skip(1).take_while(|line| line.starts_with(' ')).map(str::trim).collect()
}

#[test]
fn gate_lays_eight_squares_source_over_tap_threshold_over_flip_then_return_floor_attack_hold_release_and_lookahead() {
    assert_grid(&gate(), READOUT_ROWS, &GATE_SQUARES);
    let mut low = gate();
    low.assign("GATE", "THRESHOLD", -60.0);
    let fills = drawn(&low);
    let areas = areas(&low);
    for (name, shown) in [("THRESHOLD", "THRESH"), ("LOOKAHEAD", "LOOK"), ("SOURCE", "SOURCE")] {
        assert!(written_in(&fills, shown, areas[&cell_of(&low, name)]), "wanted Gate's {name} square to read {shown}");
    }
}

#[test]
fn space_lays_eight_squares_source_over_tap_low_high_depth_then_q_attack_recovery_and_hear() {
    assert_grid(&space(), READOUT_ROWS, &SPACE_SQUARES);
    let fills = drawn(&space());
    let areas = areas(&space());
    for (name, shown) in [("SOURCE", "SOURCE"), ("LISTEN", "HEAR")] {
        assert!(written_in(&fills, shown, areas[&cell_of(&space(), name)]), "wanted Space's {name} square to read {shown}");
    }
}

#[test]
fn utility_lays_twelve_squares_in_three_rows_under_a_four_row_readout() {
    assert_grid(&utility(limiting()), UTILITY_READOUT_ROWS, &UTILITY_SQUARES);
    let slot = utility(Utility { ceiling_db: -24.0, ..limiting() });
    let fills = drawn(&slot);
    let areas = areas(&slot);
    for (name, shown) in [("LOOKAHEAD", "LOOK"), ("TRUE PEAK", "TRUE PK"), ("WIDTH", "WIDTH"), ("CEILING", "CEILING")] {
        assert!(written_in(&fills, shown, areas[&cell_of(&slot, name)]), "wanted Utility's {name} square to read {shown}");
    }
}

#[test]
fn the_six_strips_step_from_their_outer_thirds_without_wrapping_and_open_their_list_from_the_middle() {
    assert_strip_steps(gate(), "TAP", ["POST FX", "PRE FX"]);
    assert_strip_steps(gate(), "FLIP", ["NO FLIP", "FLIP ON"]);
    assert_strip_steps(space(), "TAP", ["POST FX", "PRE FX"]);
    assert_strip_steps(utility(Utility::DEFAULT), "PLAIN WIDTH", ["LO MONO", "PLAIN"]);
    assert_strip_steps(utility(limiting()), "HARD CLIP", ["NO CLIP", "CLIP ON"]);
    assert_strip_steps(utility(limiting()), "LOOKAHEAD CURVE", ["LINE", "CURVE"]);
}

#[test]
fn hear_stays_a_toggle_that_flips_on_a_press() {
    let mut slot = space();
    let area = areas(&slot)[&cell_of(&slot, "LISTEN")];
    assert!(pressed(&mut slot, &mut Face::new(), at(area, Third::Middle)), "wanted a press on HEAR taken");
    assert_eq!(value_of(&slot, "LISTEN"), 1.0, "wanted a press on HEAR to flip it on");
    assert!(pressed(&mut slot, &mut Face::new(), at(area, Third::Middle)), "wanted a second press on HEAR taken");
    assert_eq!(value_of(&slot, "LISTEN"), 0.0, "wanted a second press on HEAR to flip it back off");
}

#[test]
fn under_hard_clip_seven_limiter_cells_refuse_every_input_and_keep_their_values() {
    let slot = utility(clipping());
    for name in CLIP_REFUSED {
        let taken = taken_inputs(&slot, cell_of(&slot, name));
        assert!(taken.is_empty(), "wanted Utility's {name} to refuse every input while HARD CLIP is on, took {taken:?}");
    }
    for (name, stored) in [("HOLD", 12.0), ("TAIL", 300.0), ("SHARE", 0.4), ("LOOKAHEAD", 4.0), ("LOOKAHEAD CURVE", 1.0), ("TRUE PEAK", 1.0)] {
        assert_eq!(value_of(&slot, name), stored, "wanted Utility's {name} to keep its stored {stored} while HARD CLIP is on");
    }
    let open = utility(Utility { hard: false, ..clipping() });
    for name in CLIP_REFUSED {
        let taken = taken_inputs(&open, cell_of(&open, name));
        assert!(taken.iter().any(|input| input.starts_with("a press") || input.starts_with("a step")), "wanted Utility's {name} to take input again once HARD CLIP is off, took {taken:?}");
    }
}

#[test]
fn under_hard_clip_each_lone_limiter_cell_reads_its_name_over_off_and_the_curve_strip_reads_off() {
    let slot = utility(clipping());
    let fills = drawn(&slot);
    let areas = areas(&slot);
    for (name, shown) in NAMED_OVER_OFF {
        let area = areas[&cell_of(&slot, name)];
        assert!(written_in(&fills, shown, area) && written_in(&fills, "OFF", area), "wanted Utility's {name} to read {shown} over OFF while HARD CLIP is on");
    }
    let curve = areas[&cell_of(&slot, "LOOKAHEAD CURVE")];
    assert!(written_in(&fills, "OFF", curve), "wanted the LOOKAHEAD CURVE strip to read OFF while HARD CLIP is on");
    assert!(!written_in(&fills, "CURVE", curve), "wanted the LOOKAHEAD CURVE strip to read OFF alone, not its stored CURVE");
    let open = utility(Utility { hard: false, ..clipping() });
    let fills = drawn(&open);
    let release = areas[&cell_of(&open, "RELEASE")];
    assert!(!written_in(&fills, "OFF", release), "wanted RELEASE to read its value again once HARD CLIP is off");
    assert!(written_in(&fills, "CURVE", curve), "wanted the LOOKAHEAD CURVE strip to read its stored CURVE once HARD CLIP is off");
}

#[test]
fn with_limit_off_a_lone_limiter_square_goes_blank_while_a_pair_still_shows() {
    let slot = utility(Utility { ceiling_db: -24.0, ..Utility::DEFAULT });
    let fills = drawn(&slot);
    let areas = areas(&slot);
    let release = areas[&cell_of(&slot, "RELEASE")];
    assert!(!written_in(&fills, "RELEASE", release), "wanted the lone RELEASE square blank while LIMIT is off");
    let ceiling = areas[&cell_of(&slot, "CEILING")];
    assert!(written_in(&fills, "CEILING", ceiling), "wanted the CEILING half of its pair still shown, dimmed, while LIMIT is off");
}

#[test]
fn an_mcp_write_under_hard_clip_names_the_seven_keys_as_kept_but_not_heard() {
    let mut app = opened();
    taken(&mut app, &format!("{ROW}/limiterOn"), "true");
    taken(&mut app, &format!("{ROW}/hardClip"), "true");
    let values = ["40", "5", "200", "0.3", "3", "\"smooth\"", "true"];
    for (key, value) in CLIP_REFUSED_KEYS.into_iter().zip(values) {
        let reply = taken(&mut app, &format!("{ROW}/{key}"), value);
        assert!(unheard(&reply).iter().any(|line| line.starts_with(&format!("{ROW}/{key}:"))), "wanted {key} written while hardClip is true listed under {UNHEARD}, got {reply}");
    }
    let read = call(&mut app, "read", &format!(r#"{{"path":"{ROW}"}}"#));
    let aside = read.aside.unwrap_or_default();
    assert!(aside.contains(HIDDEN), "wanted a read of the row to name keys {HIDDEN}, got {aside}");
    let missing: Vec<&str> = CLIP_REFUSED_KEYS.into_iter().filter(|key| !aside.split(HIDDEN).nth(1).is_some_and(|after| after.contains(key))).collect();
    assert!(missing.is_empty(), "wanted the read's hidden keys to name all seven, missing {missing:?} in {aside}");
    taken(&mut app, &format!("{ROW}/hardClip"), "false");
    let row = json::parse(&call(&mut app, "read", &format!(r#"{{"path":"{ROW}"}}"#)).text).unwrap_or(Json::Null);
    assert_eq!(row.get("holdMs").and_then(Json::as_f64), Some(5.0), "wanted holdMs written under HARD CLIP kept once it is off, got {}", row.write());
}
