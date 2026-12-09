use bp::app::{App, Event, Opened};
use bp::arp::{Arp, MidiRow};
use bp::draw::Rect;
use bp::face::{CELL, H, PITCH};
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Aim, Clip, Curve, LaneLfo, Node, Project, Row, TICKS_PER_BEAT, Track};
use support::{CHORD, CORE_ROW, FRAMES_PER_BEAT, HEIGHT, LEVEL, WIDTH, call, channels_apart, core, effect, face_rect, midi, painted, remembered, song_render};

const A: usize = 0;
const B: usize = 1;
const MIDI_ROW: usize = 0;
const REVERB: usize = 2;
const DELAY: usize = 3;
const WET_FROM: f32 = 0.0;
const WET_TO: f32 = 1.0;
const STALE_WET: f32 = 1.0;
const RAMP_BEATS: i32 = 2;
const DECAY: (&str, &str) = ("SPACE", "DECAY");
const FEEDBACK: (&str, &str) = ("LOOP", "FEEDBACK");
const OSC_LEVEL: (&str, &str) = ("OSC 1", "LEVEL");
const VELOCITY: (&str, &str) = ("MIDI", "VELOCITY");
const GATE: (&str, &str) = ("ARP", "GATE");
const SOFT: u8 = 64;
const DECAY_SWING: f64 = 0.5;
const GATE_SWING: f64 = 0.3;
const OWN_TRAVEL: f32 = 0.3;
const RENDER_BEATS: f64 = 4.0;
const SAMPLE_UNTIL: i32 = 2;
const CLOSE: f64 = 1e-6;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const RACK_X: i32 = 6;
const RACK_SHORT_OF_FACE: i32 = 10;
const MIDI_SLOT: i32 = 1;
const HEAD: i32 = 2;
const REPLACING_SOUND: &str = "Bare Core.json";
const LONE_REVERB: &str = "Lone Reverb.json";
const BARE_CORE: &str = r#"{"kind":"rack","rack":[{"kind":"core"}]}"#;
const PLAIN_REVERB: &str = r#"{"kind":"reverb"}"#;

fn knob(row: usize, (band, name): (&str, &str)) -> Aim {
    Aim::knob(row, band, name)
}

fn ramp(aim: Aim) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel: WET_FROM, bend: 0.0 }, Node { tick: RAMP_BEATS * TICKS_PER_BEAT, travel: WET_TO, bend: 0.0 }] }
}

fn flat(aim: Aim, travel: f32) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel, bend: 0.0 }] }
}

fn wave(aim: Aim, amount: f64) -> LaneLfo {
    LaneLfo { amount, ..LaneLfo::blank(aim) }
}

fn track(rack: Vec<Row>) -> Track {
    Track { rack, clips: vec![Clip::chord(0, String::new(), &CHORD)], ..Track::blank() }
}

fn soft_midi() -> Row {
    Row::Midi(MidiRow { velocity: SOFT, ..MidiRow::DEFAULT })
}

fn two_tracks(lock: bool) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.lock = lock;
    project.tracks.push(track(vec![soft_midi(), core(LEVEL), effect(Kind::Reverb)]));
    project.tracks.push(track(vec![midi(Arp::DEFAULT), core(LEVEL)]));
    project.tracks[A].automation.curves = vec![ramp(Aim::Wet(REVERB)), flat(knob(MIDI_ROW, VELOCITY), OWN_TRAVEL)];
    project.tracks[A].automation.lfos = vec![wave(knob(REVERB, DECAY), DECAY_SWING)];
    project.tracks[B].automation.curves = vec![flat(knob(CORE_ROW, OSC_LEVEL), OWN_TRAVEL), flat(knob(MIDI_ROW, VELOCITY), WET_TO - OWN_TRAVEL)];
    project.tracks[B].automation.lfos = vec![wave(knob(MIDI_ROW, GATE), GATE_SWING)];
    project
}

fn with_stale_reverb(lock: bool) -> Project {
    let mut project = two_tracks(lock);
    project.tracks[B].rack.push(effect(Kind::Reverb));
    project.tracks[B].automation.curves.push(flat(Aim::Wet(REVERB), STALE_WET));
    project
}

fn racked() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[A] = track(vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Reverb), effect(Kind::Delay)]);
    project.tracks[A].automation.curves = vec![ramp(Aim::Wet(REVERB)), flat(knob(DELAY, FEEDBACK), OWN_TRAVEL)];
    project.tracks[A].automation.lfos = vec![wave(knob(REVERB, DECAY), DECAY_SWING), wave(Aim::Wet(DELAY), GATE_SWING)];
    project
}

fn open(project: &Project, selected: usize) -> (App, Rect) {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":{selected},\"open\":{CORE_ROW}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    let face = face_rect(&painted(&mut app));
    (app, Rect::new(RACK_X, face.y, face.x - RACK_SHORT_OF_FACE, H))
}

fn slot(row: usize) -> i32 {
    if row == 0 { MIDI_SLOT } else { HEAD + row as i32 - 1 }
}

fn handle(rack: Rect, row: usize) -> (i32, i32) {
    (rack.x + CELL / 2, rack.y + slot(row) * PITCH + CELL / 2)
}

fn name_of(rack: Rect, row: usize) -> (i32, i32) {
    (rack.x + rack.w / 2, rack.y + slot(row) * PITCH + CELL / 2)
}

fn drag(app: &mut App, (x, y): (i32, i32), (to_x, to_y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Move { x, y: (y + to_y) / 2 });
    app.event(Event::Move { x: to_x, y: to_y });
    app.event(Event::Up { x: to_x, y: to_y });
    app.draw(WIDTH, HEIGHT);
}

fn press(app: &mut App, at: (i32, i32)) {
    drag(app, at, at);
}

fn select_track(app: &mut App, index: usize) {
    press(app, (TILE / 2, RAIL + index as i32 * (TILE - BORDER) + 2 * BORDER));
}

fn command(app: &mut App, letter: char) {
    app.event(Event::Key { key: Key::Char(letter), shift: false, command: true, repeat: false });
    app.draw(WIDTH, HEIGHT);
}

fn delete(app: &mut App) {
    app.event(Event::Key { key: Key::Delete, shift: false, command: false, repeat: false });
    app.draw(WIDTH, HEIGHT);
}

fn copy_row(app: &mut App, rack: Rect, row: usize) {
    press(app, name_of(rack, row));
    command(app, 'c');
}

fn replace_sound(app: &mut App) {
    let opened = app.opened(String::from(REPLACING_SOUND), Some(BARE_CORE), None);
    assert_eq!(opened, Opened::Preset, "wanted the bare Core rack to land as the selected track's sound, got {opened:?}");
    app.draw(WIDTH, HEIGHT);
}

fn on_row<T: Clone>(lanes: &[T], aim: impl Fn(&T) -> &Aim, row: usize) -> Vec<T> {
    lanes.iter().filter(|lane| aim(lane).row() == Some(row)).cloned().collect()
}

fn row_lanes(project: &Project, index: usize, row: usize) -> (Vec<Curve>, Vec<LaneLfo>) {
    let lanes = &project.tracks[index].automation;
    (on_row(&lanes.curves, |curve| &curve.aim, row), on_row(&lanes.lfos, |lfo| &lfo.aim, row))
}

fn moved(lanes: (Vec<Curve>, Vec<LaneLfo>), to: usize) -> (Vec<Curve>, Vec<LaneLfo>) {
    let (mut curves, mut lfos) = lanes;
    for curve in &mut curves {
        curve.aim.remap(&|_| Some(to));
    }
    for lfo in &mut lfos {
        lfo.aim.remap(&|_| Some(to));
    }
    (curves, lfos)
}

fn kinds(project: &Project, index: usize) -> Vec<&'static str> {
    project.tracks[index].rack.iter().map(Row::label).collect()
}

fn sampled(app: &mut App, path: &str) -> Vec<(f64, f64)> {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}","fromBeat":0,"untilBeat":{SAMPLE_UNTIL}}}"#));
    assert!(!reply.failed, "wanted {path} sampled, got {}", reply.text);
    let read = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} sampled as JSON, got {}", reply.text));
    let pairs = read.get("samples").and_then(Json::as_array).unwrap_or_else(|| panic!("wanted samples for {path}, got {}", reply.text));
    pairs.iter().filter_map(|pair| Some((pair.as_array()?.first()?.as_f64()?, pair.as_array()?.get(1)?.as_f64()?))).collect()
}

fn render(project: &Project) -> [Vec<f32>; 2] {
    song_render(project, (RENDER_BEATS * FRAMES_PER_BEAT) as usize)
}

fn pasted_from_a_to_b(project: &Project) -> (App, Project) {
    let (mut app, rack) = open(project, A);
    copy_row(&mut app, rack, REVERB);
    select_track(&mut app, B);
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    (app, pasted)
}

#[test]
fn a_reverb_copied_from_one_track_and_pasted_onto_another_brings_exactly_its_lanes() {
    let before = two_tracks(false);
    let (_, pasted) = pasted_from_a_to_b(&before);
    assert_eq!(kinds(&pasted, B), vec![MidiRow::LABEL, "Core", Kind::Reverb.label()], "wanted the copied reverb pasted under track B's Core");
    assert_eq!(row_lanes(&pasted, B, REVERB), row_lanes(&before, A, REVERB), "wanted the pasted reverb to hold exactly the copied reverb's wet curve and decay LFO, no more and no fewer");
    for row in [MIDI_ROW, CORE_ROW] {
        assert_eq!(row_lanes(&pasted, B, row), row_lanes(&before, B, row), "wanted track B's own lanes on row {row} left as they were");
    }
    assert_eq!(pasted.tracks[A].automation, before.tracks[A].automation, "wanted track A's lanes untouched by the copy");
}

#[test]
fn the_pasted_reverbs_wet_lane_drives_the_pasted_reverb() {
    let (mut app, pasted) = pasted_from_a_to_b(&two_tracks(false));
    let heard = sampled(&mut app, &format!("tracks/{B}/rack/{REVERB}/wet"));
    assert_eq!(heard, sampled(&mut app, &format!("tracks/{A}/rack/{REVERB}/wet")), "wanted the pasted reverb's wet read as the copied ramp, beat for beat");
    let (start, end) = (heard.first().map(|pair| pair.1), heard.last().map(|pair| pair.1));
    assert!(start.is_some_and(|wet| (wet - f64::from(WET_FROM)).abs() < CLOSE) && end.is_some_and(|wet| (wet - f64::from(WET_TO)).abs() < CLOSE), "wanted the pasted wet to ramp from {WET_FROM} to {WET_TO} over {RAMP_BEATS} beats, got {heard:?}");
    let mut unlaned = pasted.clone();
    unlaned.tracks[B].automation.curves.retain(|curve| curve.aim != Aim::Wet(REVERB));
    assert!(channels_apart(&render(&pasted), &render(&unlaned)).iter().all(Option::is_some), "wanted the pasted wet ramp heard on track B, the song apart from the same song without it");
}

#[test]
fn a_reverb_pasted_onto_a_track_whose_sound_was_replaced_takes_the_copied_wet_not_a_stale_one() {
    let before = with_stale_reverb(false);
    let (mut app, rack) = open(&before, B);
    replace_sound(&mut app);
    assert_eq!(kinds(&remembered(&mut app), B), vec![MidiRow::LABEL, "Core"], "wanted track B's sound replaced by the bare Core, its reverb gone");
    select_track(&mut app, A);
    copy_row(&mut app, rack, REVERB);
    select_track(&mut app, B);
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    assert_eq!(kinds(&pasted, B), vec![MidiRow::LABEL, "Core", Kind::Reverb.label()], "wanted the copied reverb pasted where track B's old reverb was");
    assert_eq!(row_lanes(&pasted, B, REVERB), row_lanes(&before, A, REVERB), "wanted the pasted reverb to hold only the copied lanes, the old reverb's wet at {STALE_WET} gone with its sound");
    let heard = sampled(&mut app, &format!("tracks/{B}/rack/{REVERB}/wet"));
    assert!(heard.first().is_some_and(|pair| (pair.1 - f64::from(WET_FROM)).abs() < CLOSE), "wanted the pasted reverb's wet to start at the copied {WET_FROM}, not the stale {STALE_WET}, got {heard:?}");
}

#[test]
fn a_track_whose_sound_was_replaced_keeps_no_lane_from_its_old_rows() {
    let before = with_stale_reverb(false);
    let (mut app, _) = open(&before, B);
    replace_sound(&mut app);
    let opened = app.opened(String::from(LONE_REVERB), Some(PLAIN_REVERB), None);
    assert_eq!(opened, Opened::Preset, "wanted a reverb preset to land on track B, got {opened:?}");
    let landed = remembered(&mut app);
    let reverb = landed.tracks[B].rack.iter().position(|row| row.label() == Kind::Reverb.label()).unwrap_or_else(|| panic!("wanted the reverb preset on track B, got {:?}", kinds(&landed, B)));
    assert_eq!(row_lanes(&landed, B, reverb), (Vec::new(), Vec::new()), "wanted the freshly landed reverb at row {reverb} free of the replaced sound's old wet curve");
    let kept: Vec<&Curve> = landed.tracks[B].automation.curves.iter().filter(|curve| curve.aim.row().is_some_and(|row| row > MIDI_ROW)).collect();
    assert!(kept.is_empty(), "wanted the replaced sound's row lanes gone, only the MIDI row's kept, got {kept:?}");
}

#[test]
fn under_lock_a_pasted_reverb_brings_no_lanes() {
    let before = two_tracks(true);
    let (_, pasted) = pasted_from_a_to_b(&before);
    assert_eq!(kinds(&pasted, B), vec![MidiRow::LABEL, "Core", Kind::Reverb.label()], "wanted the reverb still pasted under LOCK");
    assert_eq!(row_lanes(&pasted, B, REVERB), (Vec::new(), Vec::new()), "wanted the reverb pasted under LOCK to bring none of its lanes");
    for row in [MIDI_ROW, CORE_ROW] {
        assert_eq!(row_lanes(&pasted, B, row), row_lanes(&before, B, row), "wanted track B's own lanes on row {row} left under LOCK");
    }
}

#[test]
fn under_lock_a_reverb_pasted_where_a_replaced_sound_had_one_takes_no_lane_at_all() {
    let before = with_stale_reverb(true);
    let (mut app, rack) = open(&before, B);
    replace_sound(&mut app);
    select_track(&mut app, A);
    copy_row(&mut app, rack, REVERB);
    select_track(&mut app, B);
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    assert_eq!(kinds(&pasted, B), vec![MidiRow::LABEL, "Core", Kind::Reverb.label()], "wanted the reverb pasted under LOCK");
    assert_eq!(row_lanes(&pasted, B, REVERB), (Vec::new(), Vec::new()), "wanted the reverb pasted under LOCK to carry no lane, neither its own nor the replaced sound's stale wet");
}

#[test]
fn pasting_a_midi_row_over_row_zero_swaps_its_lanes_for_the_copied_ones() {
    let before = two_tracks(false);
    let (mut app, rack) = open(&before, A);
    copy_row(&mut app, rack, MIDI_ROW);
    select_track(&mut app, B);
    press(&mut app, name_of(rack, MIDI_ROW));
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    assert_eq!(pasted.tracks[B].rack.first(), Some(&soft_midi()), "wanted track A's soft MIDI row pasted over track B's row 0");
    assert_eq!(pasted.tracks[B].rack.len(), before.tracks[B].rack.len(), "wanted row 0 replaced, no row added");
    assert_eq!(row_lanes(&pasted, B, MIDI_ROW), row_lanes(&before, A, MIDI_ROW), "wanted row 0 to hold exactly the copied MIDI row's lanes, its own velocity curve and gate LFO gone");
}

#[test]
fn under_lock_pasting_a_midi_row_over_row_zero_clears_its_old_lanes() {
    let before = two_tracks(true);
    let (mut app, rack) = open(&before, A);
    copy_row(&mut app, rack, MIDI_ROW);
    select_track(&mut app, B);
    press(&mut app, name_of(rack, MIDI_ROW));
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    assert_eq!(pasted.tracks[B].rack.first(), Some(&soft_midi()), "wanted track A's soft MIDI row pasted over track B's row 0 under LOCK");
    assert_eq!(row_lanes(&pasted, B, MIDI_ROW), (Vec::new(), Vec::new()), "wanted row 0 replaced under LOCK to keep none of the old row's lanes and take none of the copied ones");
    assert_eq!(row_lanes(&pasted, B, CORE_ROW), row_lanes(&before, B, CORE_ROW), "wanted the Core's own lane left");
}

#[test]
fn deleting_a_row_drops_its_lanes_and_the_rows_below_keep_theirs() {
    let before = racked();
    let (mut app, rack) = open(&before, A);
    press(&mut app, name_of(rack, REVERB));
    delete(&mut app);
    let after = remembered(&mut app);
    assert_eq!(kinds(&after, A), vec![MidiRow::LABEL, "Core", Kind::Delay.label()], "wanted the reverb deleted");
    assert_eq!(row_lanes(&after, A, REVERB), moved(row_lanes(&before, A, DELAY), REVERB), "wanted the delay's feedback curve and wet LFO moved up with it to row {REVERB}, and none of the reverb's lanes left there");
    assert_eq!((after.tracks[A].automation.curves.len(), after.tracks[A].automation.lfos.len()), (1, 1), "wanted the reverb's wet curve and decay LFO gone with it");
}

#[test]
fn dragging_a_row_carries_its_lanes_with_it() {
    let before = racked();
    let (mut app, rack) = open(&before, A);
    drag(&mut app, handle(rack, DELAY), handle(rack, REVERB));
    let after = remembered(&mut app);
    assert_eq!(kinds(&after, A), vec![MidiRow::LABEL, "Core", Kind::Delay.label(), Kind::Reverb.label()], "wanted the delay dragged above the reverb");
    assert_eq!(row_lanes(&after, A, REVERB), moved(row_lanes(&before, A, DELAY), REVERB), "wanted the delay's lanes on row {REVERB} with it");
    assert_eq!(row_lanes(&after, A, DELAY), moved(row_lanes(&before, A, REVERB), DELAY), "wanted the reverb's lanes on row {DELAY} with it");
}

#[test]
fn an_agent_moving_or_removing_a_row_carries_or_drops_its_lanes() {
    let before = racked();
    let (mut app, _) = open(&before, A);
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/{A}/rack/{DELAY}","move":{REVERB}}}"#));
    assert!(!reply.failed, "wanted the agent's move taken, got {}", reply.text);
    let after = remembered(&mut app);
    assert_eq!(row_lanes(&after, A, REVERB), moved(row_lanes(&before, A, DELAY), REVERB), "wanted the moved delay's lanes on row {REVERB}");
    assert_eq!(row_lanes(&after, A, DELAY), moved(row_lanes(&before, A, REVERB), DELAY), "wanted the reverb's lanes on row {DELAY}");
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/{A}/rack/{REVERB}","value":null}}"#));
    assert!(!reply.failed, "wanted the agent's removal taken, got {}", reply.text);
    let after = remembered(&mut app);
    assert_eq!(kinds(&after, A), vec![MidiRow::LABEL, "Core", Kind::Reverb.label()], "wanted the delay removed");
    assert_eq!(row_lanes(&after, A, REVERB), moved(row_lanes(&before, A, REVERB), REVERB), "wanted only the reverb's lanes left, back on row {REVERB}");
    assert_eq!((after.tracks[A].automation.curves.len(), after.tracks[A].automation.lfos.len()), (1, 1), "wanted the delay's feedback curve and wet LFO gone with it");
}
