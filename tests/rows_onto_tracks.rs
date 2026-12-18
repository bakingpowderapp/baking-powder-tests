use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::Rect;
use bp::face::{CELL, H, PITCH};
use bp::fx::{self, Kind, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::mcp::Reply;
use bp::project::{Aim, Bus, CHAINS, CopiedRows, Curve, Host, LaneLfo, Node, Project, RACK_ROWS, Row, Track, chained, group, room};
use support::{CORE_ROW, HEIGHT, LEVEL, WIDTH, call, core, effect, face_rect, midi, painted, session, without_row_ids};

const ONE: usize = 0;
const TWO: usize = 1;
const THREE: usize = 2;
const DELAY: usize = 2;
const REVERB: usize = 3;
const EQ: usize = 4;
const MIDI_ROW: usize = 0;
const PARALLEL: usize = 2;
const IN_BAND: usize = 3;
const WET: f64 = 0.4;
const TIMES: usize = 2;
const DUCKING: f64 = -0.5;
const CURVED: f32 = 0.2;
const SWAYED: f64 = 0.3;
const HALF: f64 = 0.5;
const RACK_X: i32 = 6;
const RACK_SHORT_OF_FACE: i32 = 10;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const BELOW_THE_LAST_TRACK: i32 = 40;
const TRACKS: &str = "tracks";
const NOTHING_MOVED: &str = "nothing moved";
const UNPICKED: [usize; 3] = [MIDI_ROW, CORE_ROW, REVERB];
const PICKED: [usize; 2] = [DELAY, EQ];
const COPIED: &str = "Copied";
const LEFT_OUT: &str = "left out, as only effect rows copy to another rack";
const NO_EFFECT: &str = "only effect rows copy to another rack";
const OWN_RACK: &str = "is the rack those rows sit in";
const ONE_RACK: &str = "copy takes rows of one rack";
const SOURCE_UNCHANGED: &str = "tracks/0/rack unchanged";
const NO_ROOM: &str = "has no room";
const EFFECTS_ONLY: &str = "only an effect row";

fn delay() -> Row {
    let mut slot = Slot { wet: WET, bypass: true, times: TIMES, ..Slot::new(Kind::Delay) };
    if let fx::Params::Delay(p) = &mut slot.params {
        p.ducking = DUCKING;
        p.sync_l = true;
    }
    Row::Effect(slot)
}

fn keyed(source: usize) -> Row {
    let mut slot = Slot::new(Kind::Sidechain);
    slot.wire(Some(source), false);
    Row::Effect(slot)
}

fn source_of(row: &Row) -> Option<usize> {
    match row {
        Row::Effect(slot) => slot.source().map(|(track, _)| track),
        _ => None,
    }
}

fn parallel(chains: [usize; 2]) -> Row {
    let mut row = Row::from_json(&json::parse(r#"{"kind":"parallel","bandCount":2}"#).expect("wanted the parallel row's JSON")).expect("wanted the parallel row");
    let mut rows = [0; CHAINS];
    rows[..2].copy_from_slice(&chains);
    row.set_chains(rows);
    row
}

fn bus(levels: [f64; 2]) -> Row {
    Row::Bus(Bus { levels, ..Bus::DEFAULT })
}

fn song(racks: Vec<Vec<Row>>) -> Project {
    let mut project = Project::new();
    project.tracks = racks.into_iter().zip(["one", "two", "three"]).map(|(rack, name)| Track { name: String::from(name), rack, ..Track::blank() }).collect();
    project.seed();
    project.identify();
    project
}

fn plain() -> Vec<Row> {
    vec![midi(Arp::DEFAULT), core(LEVEL)]
}

fn with(rows: Vec<Row>) -> Vec<Row> {
    plain().into_iter().chain(rows).collect()
}

fn two_tracks() -> Project {
    song(vec![with(vec![delay(), effect(Kind::Reverb), effect(Kind::Eq)]), with(vec![effect(Kind::Chorus)])])
}

fn ids(rack: &[Row]) -> Vec<String> {
    rack.iter().map(|row| String::from(row.id().as_str())).collect()
}

fn id(row: &Row) -> String {
    String::from(row.id().as_str())
}

fn text(project: &Project) -> String {
    project.to_json().write()
}

fn knob(kind: Kind, at: usize) -> (&'static str, &'static str) {
    let knob = &kind.knobs()[at];
    (knob.band, knob.name)
}

fn curve(row: usize, (band, name): (&str, &str)) -> Curve {
    Curve { aim: Aim::knob(row, band, name), lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel: CURVED, bend: 0.0 }] }
}

fn lfo(row: usize, (band, name): (&str, &str)) -> LaneLfo {
    LaneLfo { amount: SWAYED, ..LaneLfo::blank(Aim::knob(row, band, name)) }
}

fn lanes_on(project: &Project, track: usize) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let automation = &project.tracks[track].automation;
    (automation.curves.iter().map(|curve| curve.aim.row()).collect(), automation.lfos.iter().map(|lfo| lfo.aim.row()).collect())
}

fn automated(lock: bool) -> Project {
    let mut project = two_tracks();
    project.lock = lock;
    project.tracks[ONE].automation.curves = vec![curve(DELAY, knob(Kind::Delay, 0)), curve(EQ, knob(Kind::Eq, 0))];
    project.tracks[ONE].automation.lfos = vec![lfo(DELAY, knob(Kind::Delay, 1))];
    project
}

fn open(project: &Project, open: usize) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0,\"open\":{open}}}", text(project));
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn rows(app: &mut App, track: usize) -> Vec<Json> {
    read(app, &format!("tracks/{track}/rack")).as_array().map(<[Json]>::to_vec).unwrap_or_default()
}

fn read_id(row: &Json) -> String {
    String::from(row.get("id").and_then(Json::as_str).unwrap_or_else(|| panic!("wanted every row read with its id, got {}", row.write())))
}

fn moved(app: &mut App, from: &str, to: &str) -> String {
    let args = format!(r#"{{"path":"{from}","move":"{to}"}}"#);
    let reply = call(app, "write", &args);
    assert!(!reply.failed, "wanted {args} taken, got {}", reply.text);
    reply.text
}

fn refused(app: &mut App, from: &str, to: &str) -> String {
    let args = format!(r#"{{"path":"{from}","move":"{to}"}}"#);
    let reply = call(app, "write", &args);
    assert!(reply.failed, "wanted {args} refused, got {}", reply.text);
    reply.text
}

fn tracks_read(app: &mut App) -> String {
    read(app, TRACKS).write()
}

fn handed(project: &Project, row: usize, to: usize) -> Project {
    let mut after = project.clone();
    assert!(after.hand_row(Host::Track(ONE), row, Host::Track(to)).is_some(), "wanted row {row} of track one handed to track {to}");
    after
}

fn rack_rect(app: &mut App) -> Rect {
    let face = face_rect(&painted(app));
    Rect::new(RACK_X, face.y, face.x - RACK_SHORT_OF_FACE, H)
}

fn grip(rack: Rect, row: usize) -> (i32, i32) {
    (rack.x + CELL / 2, rack.y + (row as i32 + 1) * PITCH + CELL / 2)
}

fn track_row(slot: usize) -> (i32, i32) {
    (WIDTH / 2, RAIL + slot as i32 * (TILE - BORDER) + TILE / 2)
}

fn drag(app: &mut App, (x, y): (i32, i32), (to_x, to_y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Move { x: (x + to_x) / 2, y: (y + to_y) / 2 });
    app.event(Event::Move { x: to_x, y: to_y });
    app.event(Event::Up { x: to_x, y: to_y });
    app.event(Event::Leave);
    app.draw(WIDTH, HEIGHT);
}

fn command(app: &mut App, letter: char, shift: bool) {
    app.event(Event::Key { key: Key::Char(letter), shift, command: true, repeat: false });
    app.event(Event::KeyUp { key: Key::Char(letter) });
    app.draw(WIDTH, HEIGHT);
}

fn undo(app: &mut App) {
    command(app, 'z', false);
}

fn redo(app: &mut App) {
    command(app, 'z', true);
}

fn three_tracks() -> Project {
    song(vec![with(vec![delay(), effect(Kind::Reverb), effect(Kind::Eq)]), with(vec![effect(Kind::Chorus)]), plain()])
}

fn copied(project: &Project, rows: &[usize], to: usize) -> (Project, CopiedRows) {
    let mut after = project.clone();
    let copy = after.copy_rows(Host::Track(ONE), rows, Host::Track(to)).unwrap_or_else(|| panic!("wanted rows {rows:?} of track one copied to track {to}"));
    (after, copy)
}

fn tracks_unnamed(app: &mut App) -> String {
    without_row_ids(&read(app, TRACKS)).write()
}

fn track_read(app: &mut App, track: usize) -> String {
    read(app, &format!("tracks/{track}")).write()
}

fn shift_click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Modifiers { shift: true, command: false });
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Modifiers { shift: false, command: false });
    app.draw(WIDTH, HEIGHT);
}

fn pick_only(app: &mut App, rack: Rect, unpicked: &[usize]) {
    command(app, 'a', false);
    for &row in unpicked {
        shift_click(app, grip(rack, row));
    }
}

fn tile(slot: usize) -> (i32, i32) {
    (TILE / 2, RAIL + slot as i32 * (TILE - BORDER) + 2 * BORDER)
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.draw(WIDTH, HEIGHT);
}

fn copy_write(app: &mut App, to: &str, rows: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{to}","copy":{rows}}}"#))
}

#[test]
fn a_handed_row_lands_last_on_the_target_whole_and_leaves_its_source() {
    let mut project = two_tracks();
    let before = project.clone();
    let row = before.tracks[ONE].rack[DELAY];
    let was = before.tracks[TWO].rack.len();
    assert!(project.hands(Host::Track(ONE), DELAY, Host::Track(TWO)), "wanted track two able to take track one's delay");
    let handed = project.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).expect("wanted the delay handed to track two");
    assert_eq!(handed.landed, was..was + 1, "wanted the delay landed last, at track two's old length {was}");
    let target = &project.tracks[TWO].rack;
    assert!(target[was] == row, "wanted the delay landed with its settings, wet {WET}, bypass and times {TIMES}, got {:?}", target[was]);
    let Row::Effect(slot) = target[was] else { panic!("wanted an effect landed, got {:?}", target[was]) };
    assert_eq!((slot.wet, slot.bypass, slot.times), (WET, true, TIMES), "wanted wet, bypass and times kept");
    assert_eq!(id(&target[was]), id(&row), "wanted the delay's id kept");
    assert_eq!(ids(&target[..was]), ids(&before.tracks[TWO].rack), "wanted track two's own rows left where they were, ids and all");
    assert!(target[..was] == before.tracks[TWO].rack[..], "wanted track two's own rows left as they were");
    let source = &project.tracks[ONE].rack;
    assert!(!ids(source).contains(&id(&row)), "wanted the delay gone from track one, got ids {:?}", ids(source));
    let wanted: Vec<String> = [0, 1, REVERB, EQ].iter().map(|&at| id(&before.tracks[ONE].rack[at])).collect();
    assert_eq!(ids(source), wanted, "wanted track one left its midi row, Core, reverb and EQ in order");
    assert_eq!(handed.left, vec![Some(0), Some(1), None, Some(DELAY), Some(REVERB)], "wanted left to map the delay to nothing and the rows below it up one");
    assert_eq!(handed.joined, (0..was).map(Some).collect::<Vec<_>>(), "wanted joined to keep track two's rows where they were");
    assert!(handed.carried && handed.unwired == 0, "wanted nothing dropped or unwired, got carried {} and unwired {}", handed.carried, handed.unwired);
}

#[test]
fn a_write_moves_a_row_to_another_rack_as_hand_row_does() {
    let project = two_tracks();
    let mut app = open(&project, CORE_ROW);
    let row = rows(&mut app, ONE)[DELAY].clone();
    let reply = moved(&mut app, "tracks/0/rack/2", "tracks/1/rack");
    assert!(reply.contains(&format!("its id {} kept", read_id(&row))), "wanted the reply to say the delay kept its id, got {reply}");
    let target = rows(&mut app, TWO);
    assert_eq!(target.last().map(Json::write), Some(row.write()), "wanted the delay read last on track two exactly as it read on track one");
    let source = rows(&mut app, ONE);
    assert!(source.iter().all(|entry| read_id(entry) != read_id(&row)), "wanted the delay gone from track one");
    assert_eq!(source.len(), project.tracks[ONE].rack.len() - 1, "wanted track one a row shorter");
    let mut expected = open(&handed(&project, DELAY, TWO), CORE_ROW);
    assert_eq!(tracks_read(&mut app), tracks_read(&mut expected), "wanted the write to leave the tracks as hand_row does");
}

#[test]
fn a_row_handed_to_its_own_track_moves_nothing() {
    let mut project = two_tracks();
    let before = text(&project);
    assert!(!project.hands(Host::Track(ONE), DELAY, Host::Track(ONE)), "wanted no track offered its own row");
    assert!(project.hand_row(Host::Track(ONE), DELAY, Host::Track(ONE)).is_none(), "wanted hand_row to refuse a row's own track");
    assert_eq!(text(&project), before, "wanted the project unchanged");
    let mut app = open(&two_tracks(), CORE_ROW);
    let tracks = tracks_read(&mut app);
    let reply = moved(&mut app, "tracks/0/rack/2", "tracks/0/rack");
    assert!(reply.contains(NOTHING_MOVED), "wanted a move to the row's own rack answered with {NOTHING_MOVED}, got {reply}");
    assert_eq!(tracks_read(&mut app), tracks, "wanted the tracks unchanged by a move to the row's own rack");
}

#[test]
fn a_full_rack_takes_no_row_and_the_write_says_it_has_no_room() {
    let full = with((2..RACK_ROWS).map(|_| effect(Kind::Utility)).collect());
    let mut project = song(vec![with(vec![delay()]), full]);
    assert_eq!(project.tracks[TWO].rack.len(), RACK_ROWS, "wanted track two's rack full");
    let before = text(&project);
    assert!(!project.hands(Host::Track(ONE), DELAY, Host::Track(TWO)), "wanted a full rack offered no row");
    assert!(project.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).is_none(), "wanted hand_row to refuse a full rack");
    assert_eq!(text(&project), before, "wanted the project unchanged");
    let mut app = open(&project, CORE_ROW);
    let tracks = tracks_read(&mut app);
    let reply = refused(&mut app, "tracks/0/rack/2", "tracks/1/rack");
    assert!(reply.contains(NO_ROOM), "wanted the refusal to say track two {NO_ROOM}, got {reply}");
    assert_eq!(tracks_read(&mut app), tracks, "wanted the tracks unchanged by the refused move");
}

#[test]
fn a_row_counted_several_times_needs_room_for_each() {
    let nearly = with((2..RACK_ROWS - 1).map(|_| effect(Kind::Utility)).collect());
    let mut project = song(vec![with(vec![delay()]), nearly]);
    assert!(!project.hands(Host::Track(ONE), DELAY, Host::Track(TWO)), "wanted a rack with one row free offered no delay counted {TIMES} times");
    let before = text(&project);
    assert!(project.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).is_none(), "wanted hand_row to refuse it");
    assert_eq!(text(&project), before, "wanted the project unchanged");
}

#[test]
fn a_midi_or_core_row_is_never_handed() {
    let mut project = two_tracks();
    let before = text(&project);
    for row in [MIDI_ROW, CORE_ROW] {
        assert!(!project.hands(Host::Track(ONE), row, Host::Track(TWO)), "wanted row {row} offered to no track");
        assert!(project.hand_row(Host::Track(ONE), row, Host::Track(TWO)).is_none(), "wanted hand_row to refuse row {row}");
    }
    assert_eq!(text(&project), before, "wanted the project unchanged");
    let mut app = open(&project, CORE_ROW);
    let tracks = tracks_read(&mut app);
    for from in ["tracks/0/rack/0", "tracks/0/rack/1"] {
        let reply = refused(&mut app, from, "tracks/1/rack");
        assert!(reply.contains(EFFECTS_ONLY), "wanted {from} refused as not an effect row, saying {EFFECTS_ONLY}, got {reply}");
    }
    assert_eq!(tracks_read(&mut app), tracks, "wanted the tracks unchanged by the refused moves");
}

#[test]
fn a_parallel_row_moves_with_its_chain_in_one_block() {
    let source = with(vec![parallel([1, 1]), delay(), effect(Kind::Reverb), effect(Kind::Eq)]);
    let mut project = song(vec![source, with(vec![parallel([1, 0]), effect(Kind::Chorus)])]);
    let before = project.clone();
    let was = before.tracks[TWO].rack.len();
    let handed = project.hand_row(Host::Track(ONE), PARALLEL, Host::Track(TWO)).expect("wanted the parallel row handed to track two");
    assert_eq!(handed.landed, was..was + 3, "wanted the parallel row and its two chained rows landed last as one block");
    let target = &project.tracks[TWO].rack;
    assert_eq!(ids(&target[was..]), ids(&before.tracks[ONE].rack[PARALLEL..PARALLEL + 3]), "wanted the parallel row, delay and reverb landed in order");
    assert!(target[was..] == before.tracks[ONE].rack[PARALLEL..PARALLEL + 3], "wanted the three rows landed with their settings");
    assert_eq!(target[was].chains().map(|chains| chains[..2].to_vec()), Some(vec![1, 1]), "wanted the parallel row's bands to keep a row each");
    assert_eq!(group(target, was), was..was + 3, "wanted the landed parallel row to run its chain");
    assert_eq!(group(target, PARALLEL), PARALLEL..PARALLEL + 2, "wanted track two's own parallel row to keep only its own chain");
    assert_eq!(ids(&project.tracks[ONE].rack), ids(&[before.tracks[ONE].rack[0], before.tracks[ONE].rack[1], before.tracks[ONE].rack[EQ + 1]]), "wanted track one left its midi row, Core and EQ");
}

#[test]
fn a_row_from_a_band_lands_outside_every_band_of_the_target() {
    let source = with(vec![parallel([1, 1]), delay(), effect(Kind::Reverb), effect(Kind::Eq)]);
    let mut project = song(vec![source, with(vec![parallel([1, 0]), effect(Kind::Chorus)])]);
    let before = project.clone();
    let was = before.tracks[TWO].rack.len();
    let handed = project.hand_row(Host::Track(ONE), IN_BAND, Host::Track(TWO)).expect("wanted the delay in band 1 handed to track two");
    assert_eq!(handed.landed, was..was + 1, "wanted the delay alone landed last");
    let target = &project.tracks[TWO].rack;
    assert_eq!(id(&target[was]), id(&before.tracks[ONE].rack[IN_BAND]), "wanted the delay landed last");
    assert_eq!(group(target, PARALLEL), PARALLEL..PARALLEL + 2, "wanted the delay outside track two's parallel row's bands");
    assert_eq!(target[PARALLEL].chains().map(|chains| chains[..2].to_vec()), Some(vec![1, 0]), "wanted track two's parallel row's bands unchanged");
    let left = &project.tracks[ONE].rack;
    assert_eq!(left[PARALLEL].chains().map(|chains| chains[..2].to_vec()), Some(vec![0, 1]), "wanted the source's first band emptied and its second kept");
    assert_eq!(ids(left), ids(&[before.tracks[ONE].rack[0], before.tracks[ONE].rack[1], before.tracks[ONE].rack[PARALLEL], before.tracks[ONE].rack[REVERB + 1], before.tracks[ONE].rack[EQ + 1]]), "wanted the source's other rows kept in order");
}

#[test]
fn an_agents_move_undoes_to_the_exact_earlier_document_and_redoes() {
    let mut app = open(&automated(false), CORE_ROW);
    let before = tracks_read(&mut app);
    moved(&mut app, "tracks/0/rack/2", "tracks/1/rack");
    let after = tracks_read(&mut app);
    assert_ne!(after, before, "wanted the move to change the tracks");
    let undone = call(&mut app, "undo", "{}");
    assert!(!undone.failed, "wanted the move undone, got {}", undone.text);
    assert_eq!(tracks_read(&mut app), before, "wanted one undo to give back the tracks exactly as they were, ids and lanes included");
    let redone = call(&mut app, "redo", "{}");
    assert!(!redone.failed, "wanted the move redone, got {}", redone.text);
    assert_eq!(tracks_read(&mut app), after, "wanted the redo to repeat the move exactly");
}

#[test]
fn a_handed_rows_curve_and_lfo_land_on_it_and_the_rows_below_renumber() {
    let built = automated(false);
    let mut project = built.clone();
    let was = project.tracks[TWO].rack.len();
    let handed = project.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).expect("wanted the delay handed to track two");
    assert!(handed.carried, "wanted the lanes carried with automationLock off");
    assert_eq!(lanes_on(&project, TWO), (vec![Some(was)], vec![Some(was)]), "wanted the delay's curve and LFO on track two's row {was}, where it landed");
    assert_eq!(lanes_on(&project, ONE), (vec![Some(EQ - 1)], vec![]), "wanted only the EQ's curve left on track one, renumbered up to row {}", EQ - 1);
    let target = &project.tracks[TWO].automation;
    assert_eq!(target.curves[0].nodes, curve(DELAY, knob(Kind::Delay, 0)).nodes, "wanted the curve's nodes kept");
    assert_eq!(target.lfos[0].amount, SWAYED, "wanted the LFO's amount kept");
    assert_eq!((handed.lanes.curves.len(), handed.lanes.lfos.len()), (1, 1), "wanted Handed to name the one curve and one LFO moved");
    let mut app = open(&built, CORE_ROW);
    let reply = moved(&mut app, "tracks/0/rack/2", "tracks/1/rack");
    assert!(reply.contains("1 curve, 1 LFO lane on it moved with it"), "wanted the reply to name the curve and LFO moved with the delay, got {reply}");
    let mut expected = open(&project, CORE_ROW);
    assert_eq!(tracks_read(&mut app), tracks_read(&mut expected), "wanted the write to carry the lanes as hand_row does, got {reply}");
}

#[test]
fn automation_lock_drops_a_handed_rows_lanes() {
    let built = automated(true);
    let mut project = built.clone();
    let handed = project.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).expect("wanted the delay handed to track two");
    assert!(!handed.carried, "wanted carried false with automationLock on");
    assert_eq!(lanes_on(&project, TWO), (vec![], vec![]), "wanted no lane on track two with automationLock on");
    assert_eq!(lanes_on(&project, ONE), (vec![Some(EQ - 1)], vec![]), "wanted the delay's lanes gone from track one and the EQ's curve renumbered");
    let mut app = open(&built, CORE_ROW);
    let reply = moved(&mut app, "tracks/0/rack/2", "tracks/1/rack");
    assert!(reply.contains("dropped, as automationLock is on"), "wanted the reply to say the lanes were dropped for automationLock, got {reply}");
    let mut expected = open(&project, CORE_ROW);
    assert_eq!(tracks_read(&mut app), tracks_read(&mut expected), "wanted the write to drop the lanes as hand_row does");
}

#[test]
fn a_sidechain_keyed_from_its_new_track_is_unwired() {
    let mut project = song(vec![with(vec![keyed(TWO)]), plain()]);
    let handed = project.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).expect("wanted the sidechain handed to track two");
    assert_eq!(handed.unwired, 1, "wanted one row unwired");
    assert_eq!(source_of(&project.tracks[TWO].rack[handed.landed.start]), None, "wanted the sidechain no longer keyed from track two, its own track now");
}

#[test]
fn a_sidechain_that_would_loop_is_unwired_and_one_that_would_not_is_kept() {
    let mut looping = song(vec![with(vec![keyed(THREE)]), plain(), with(vec![keyed(TWO)])]);
    let handed = looping.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).expect("wanted the sidechain handed to track two");
    assert_eq!(handed.unwired, 1, "wanted the sidechain unwired, track three keying from track two");
    assert_eq!(source_of(&looping.tracks[TWO].rack[handed.landed.start]), None, "wanted the sidechain cleared rather than loop through track three");
    let mut kept = song(vec![with(vec![keyed(THREE)]), plain(), plain()]);
    let handed = kept.hand_row(Host::Track(ONE), DELAY, Host::Track(TWO)).expect("wanted the sidechain handed to track two");
    assert_eq!(handed.unwired, 0, "wanted nothing unwired");
    assert_eq!(source_of(&kept.tracks[TWO].rack[handed.landed.start]), Some(THREE), "wanted the sidechain still keyed from track three");
    let mut app = open(&song(vec![with(vec![keyed(TWO)]), plain()]), CORE_ROW);
    let reply = moved(&mut app, "tracks/0/rack/2", "tracks/1/rack");
    assert!(reply.contains("sourceTrack"), "wanted the reply to say the sourceTrack was cleared, got {reply}");
    let landed = rows(&mut app, TWO);
    assert!(landed.last().is_some_and(|row| row.get("sourceTrack").is_none()), "wanted the sidechain read on track two with no sourceTrack, got {:?}", landed.last().map(Json::write));
}

#[test]
fn a_row_lands_above_a_target_bus_row_and_a_source_loses_an_empty_default_bus_row() {
    let mut project = song(vec![with(vec![bus([1.0, 1.0]), effect(Kind::Reverb)]), with(vec![bus([HALF, 1.0])])]);
    assert_eq!(project.tracks[ONE].rack.len(), 4, "wanted track one's default bus row kept with a row below it");
    let before = project.clone();
    let handed = project.hand_row(Host::Track(ONE), REVERB, Host::Track(TWO)).expect("wanted the reverb handed to track two");
    assert_eq!(handed.landed, 2..3, "wanted the reverb landed above track two's bus row");
    let target = &project.tracks[TWO].rack;
    assert_eq!(ids(target), ids(&[before.tracks[TWO].rack[0], before.tracks[TWO].rack[1], before.tracks[ONE].rack[REVERB], before.tracks[TWO].rack[2]]), "wanted track two's bus row still last, under the reverb");
    assert_eq!(ids(&project.tracks[ONE].rack), ids(&before.tracks[ONE].rack[..2]), "wanted track one's default bus row gone, left last with nothing below it");
    assert_eq!(handed.left, vec![Some(0), Some(1), None, None], "wanted left to map the removed bus row and the reverb to nothing");
    let mut app = open(&before, CORE_ROW);
    let reply = moved(&mut app, "tracks/0/rack/3", "tracks/1/rack");
    assert!(reply.contains("above its bus row") && reply.contains("bus row at tracks/0/rack/2"), "wanted the reply to name the landing above the bus row and the bus row removed, got {reply}");
    let mut expected = open(&project, CORE_ROW);
    assert_eq!(tracks_read(&mut app), tracks_read(&mut expected), "wanted the write to leave the tracks as hand_row does");
}

#[test]
fn a_grip_dropped_on_its_own_track_or_empty_track_view_changes_nothing() {
    let project = two_tracks();
    let mut app = open(&project, CORE_ROW);
    let before = tracks_read(&mut app);
    let rack = rack_rect(&mut app);
    drag(&mut app, grip(rack, DELAY), track_row(ONE));
    assert_eq!(tracks_read(&mut app), before, "wanted the delay's grip dropped on its own track to change nothing");
    let (x, y) = track_row(TWO);
    drag(&mut app, grip(rack, DELAY), (x, y + TILE / 2 + BELOW_THE_LAST_TRACK));
    assert_eq!(tracks_read(&mut app), before, "wanted the delay's grip dropped on the empty track view below the last track to change nothing");
}

#[test]
fn a_grip_dropped_outside_the_rack_and_the_track_view_still_removes_its_row() {
    let project = two_tracks();
    let mut app = open(&project, CORE_ROW);
    let rack = rack_rect(&mut app);
    drag(&mut app, grip(rack, DELAY), (rack.x + rack.w + 2 * CELL, rack.y + H / 2));
    let left: Vec<String> = rows(&mut app, ONE).iter().map(read_id).collect();
    let wanted: Vec<String> = [0, 1, REVERB, EQ].iter().map(|&at| id(&project.tracks[ONE].rack[at])).collect();
    assert_eq!(left, wanted, "wanted the delay removed when its grip is dropped on the face");
    assert_eq!(rows(&mut app, TWO).len(), project.tracks[TWO].rack.len(), "wanted track two left as it was");
}

#[test]
fn a_copied_row_lands_last_on_the_target_with_a_fresh_id_and_leaves_its_source_untouched() {
    let before = automated(false);
    let (after, copy) = copied(&before, &[DELAY], TWO);
    let was = before.tracks[TWO].rack.len();
    assert_eq!(ids(&after.tracks[ONE].rack), ids(&before.tracks[ONE].rack), "wanted the source's ids untouched");
    assert!(after.tracks[ONE].rack == before.tracks[ONE].rack, "wanted the source's rows untouched");
    assert_eq!(after.tracks[ONE].automation, before.tracks[ONE].automation, "wanted the source's lanes untouched");
    let target = &after.tracks[TWO].rack;
    assert_eq!(target.len(), was + 1, "wanted track two one row longer");
    assert!(target[was] == before.tracks[ONE].rack[DELAY], "wanted the copy last on track two with the delay's settings, got {:?}", target[was]);
    let Row::Effect(slot) = target[was] else { panic!("wanted an effect copied, got {:?}", target[was]) };
    assert_eq!((slot.wet, slot.bypass, slot.times), (WET, true, TIMES), "wanted wet, bypass and times copied");
    let every: Vec<String> = before.tracks.iter().flat_map(|track| ids(&track.rack)).collect();
    assert!(!every.contains(&id(&target[was])), "wanted the copy given an id no row had, got {}", id(&target[was]));
    assert_eq!(ids(&target[..was]), ids(&before.tracks[TWO].rack), "wanted track two's own rows left where they were, ids and all");
    assert_eq!(copy.rows, vec![DELAY], "wanted CopiedRows to name the delay");
    assert_eq!(copy.landed, was..was + 1, "wanted the copy landed at track two's old length {was}");
    assert_eq!(copy.joined, (0..was).map(Some).collect::<Vec<_>>(), "wanted joined to keep track two's rows where they were");
    assert!(copy.carried && copy.unwired == 0, "wanted lanes carried and nothing unwired, got carried {} and unwired {}", copy.carried, copy.unwired);
}

#[test]
fn copies_land_above_a_target_bus_row_and_joined_moves_it_down_by_their_count() {
    let before = song(vec![with(vec![delay(), effect(Kind::Reverb), effect(Kind::Eq)]), with(vec![bus([HALF, 1.0])])]);
    let (after, copy) = copied(&before, &[DELAY, REVERB], TWO);
    assert_eq!(copy.landed, 2..4, "wanted the delay and reverb landed above track two's bus row");
    assert_eq!(copy.joined, vec![Some(0), Some(1), Some(4)], "wanted joined to move the bus row down two");
    let target = &after.tracks[TWO].rack;
    assert!(target[4] == before.tracks[TWO].rack[2] && id(&target[4]) == id(&before.tracks[TWO].rack[2]), "wanted track two's bus row still last, id and all");
    assert!(target[2..4] == before.tracks[ONE].rack[DELAY..=REVERB], "wanted the delay then the reverb above it");
    assert!(after.tracks[ONE].rack == before.tracks[ONE].rack && ids(&after.tracks[ONE].rack) == ids(&before.tracks[ONE].rack), "wanted track one untouched, ids and all");
    assert_eq!(after.tracks[ONE].automation, before.tracks[ONE].automation, "wanted track one's lanes untouched");
}

#[test]
fn a_copied_parallel_row_takes_its_chain_and_a_copied_band_row_lands_in_no_band() {
    let source = with(vec![parallel([1, 1]), delay(), effect(Kind::Reverb), effect(Kind::Eq)]);
    let before = song(vec![source, with(vec![parallel([1, 0]), effect(Kind::Chorus)])]);
    let was = before.tracks[TWO].rack.len();
    let (whole, copy) = copied(&before, &[PARALLEL], TWO);
    assert_eq!(copy.landed, was..was + 3, "wanted the parallel row and its two chained rows landed last as one block");
    let target = &whole.tracks[TWO].rack;
    assert!(target[was..] == before.tracks[ONE].rack[PARALLEL..PARALLEL + 3], "wanted the parallel row, delay and reverb copied in order");
    assert_eq!(group(target, was), was..was + 3, "wanted the copied parallel row to run its chain");
    assert_eq!(group(target, PARALLEL), PARALLEL..PARALLEL + 2, "wanted track two's own parallel row to keep only its own chain");
    assert!(whole.tracks[ONE].rack == before.tracks[ONE].rack && ids(&whole.tracks[ONE].rack) == ids(&before.tracks[ONE].rack), "wanted the source untouched");
    let (banded, copy) = copied(&before, &[IN_BAND], TWO);
    assert_eq!(copy.landed, was..was + 1, "wanted the band's delay alone landed last");
    assert_eq!(chained(&banded.tracks[TWO].rack, was), None, "wanted the copy in no band of track two");
    assert_eq!(banded.tracks[ONE].rack[PARALLEL].chains().map(|chains| chains[..2].to_vec()), Some(vec![1, 1]), "wanted the source's bands untouched");
}

#[test]
fn rows_named_in_any_order_copy_in_rack_order_as_one_block() {
    let before = two_tracks();
    let was = before.tracks[TWO].rack.len();
    let (forward, along) = copied(&before, &[DELAY, EQ], TWO);
    let (backward, against) = copied(&before, &[EQ, DELAY], TWO);
    assert!(forward.tracks[TWO].rack == backward.tracks[TWO].rack, "wanted the same rows landed whatever order they were named in");
    assert_eq!((along.rows.clone(), along.landed.clone()), (against.rows, against.landed), "wanted the same rows named and landed");
    assert_eq!(along.rows, vec![DELAY, EQ], "wanted the rows held in rack order");
    assert_eq!(along.landed, was..was + 2, "wanted the two copies together, last");
    let target = &forward.tracks[TWO].rack;
    assert!(target[was] == before.tracks[ONE].rack[DELAY] && target[was + 1] == before.tracks[ONE].rack[EQ], "wanted the delay above the EQ, as in the source");
}

#[test]
fn only_effect_rows_copy_and_rows_with_none_copy_nothing() {
    let before = two_tracks();
    let (after, copy) = copied(&before, &[CORE_ROW, EQ], TWO);
    assert_eq!(copy.rows, vec![EQ], "wanted only the EQ held of the Core and the EQ");
    let was = before.tracks[TWO].rack.len();
    assert_eq!(after.tracks[TWO].rack.len(), was + 1, "wanted only the EQ copied");
    assert!(after.tracks[TWO].rack[was] == before.tracks[ONE].rack[EQ], "wanted the EQ landed last");
    let mut project = two_tracks();
    let text_before = text(&project);
    assert!(!project.copyable(Host::Track(ONE), &[MIDI_ROW, CORE_ROW], Host::Track(TWO)), "wanted a MIDI row and a Core never copyable");
    assert!(project.copy_rows(Host::Track(ONE), &[MIDI_ROW, CORE_ROW], Host::Track(TWO)).is_none(), "wanted copy_rows to refuse rows with no effect among them");
    assert_eq!(text(&project), text_before, "wanted the project unchanged");
}

#[test]
fn a_rack_one_row_short_takes_no_copy_and_rows_count_once_for_each_time() {
    let short_by_one = with((2..RACK_ROWS - 1).map(|_| effect(Kind::Utility)).collect());
    let mut project = song(vec![with(vec![delay(), effect(Kind::Reverb)]), short_by_one]);
    assert_eq!(room(&project.tracks[TWO].rack), 1, "wanted track two one row from full");
    let text_before = text(&project);
    assert!(!project.copyable(Host::Track(ONE), &[DELAY], Host::Track(TWO)), "wanted a delay counted {TIMES} times refused where one row is free");
    assert!(project.copy_rows(Host::Track(ONE), &[DELAY], Host::Track(TWO)).is_none(), "wanted copy_rows to refuse it");
    assert_eq!(text(&project), text_before, "wanted the project unchanged");
    assert!(project.copyable(Host::Track(ONE), &[REVERB], Host::Track(TWO)), "wanted a reverb counted once to fit the one free row");
    let roomy = with((2..RACK_ROWS - 2).map(|_| effect(Kind::Utility)).collect());
    let project = song(vec![with(vec![delay(), effect(Kind::Reverb)]), roomy]);
    assert!(project.copyable(Host::Track(ONE), &[DELAY], Host::Track(TWO)), "wanted the delay counted {TIMES} times to fit two free rows");
    assert!(!project.copyable(Host::Track(ONE), &[DELAY, REVERB], Host::Track(TWO)), "wanted the delay and reverb, three rows counted, refused where two are free");
}

#[test]
fn no_row_copies_to_its_own_rack() {
    let mut project = two_tracks();
    let text_before = text(&project);
    assert!(!project.copyable(Host::Track(ONE), &[DELAY], Host::Track(ONE)), "wanted no rack offered its own row");
    assert!(project.copy_rows(Host::Track(ONE), &[DELAY, EQ], Host::Track(ONE)).is_none(), "wanted copy_rows to refuse a row's own rack");
    assert_eq!(text(&project), text_before, "wanted the project unchanged");
}

#[test]
fn copied_rows_lanes_land_on_the_copies_unless_automation_lock_is_on() {
    let before = automated(false);
    let was = before.tracks[TWO].rack.len();
    let (after, copy) = copied(&before, &[DELAY, EQ], TWO);
    assert!(copy.carried, "wanted the lanes carried with automationLock off");
    let (mut curves, lfos) = lanes_on(&after, TWO);
    curves.sort_unstable();
    assert_eq!((curves, lfos), (vec![Some(was), Some(was + 1)], vec![Some(was)]), "wanted the delay's curve and LFO on its copy at row {was} and the EQ's curve on its copy at row {}", was + 1);
    assert_eq!((copy.lanes.curves.len(), copy.lanes.lfos.len()), (2, 1), "wanted CopiedRows to name the two curves and the LFO copied");
    let target = &after.tracks[TWO].automation;
    assert!(target.curves.iter().all(|curve| curve.nodes == before.tracks[ONE].automation.curves[0].nodes), "wanted the curves' nodes copied");
    assert_eq!(target.lfos[0].amount, SWAYED, "wanted the LFO's amount copied");
    assert_eq!(after.tracks[ONE].automation, before.tracks[ONE].automation, "wanted the source's lanes untouched");
    let locked = automated(true);
    let (after, copy) = copied(&locked, &[DELAY, EQ], TWO);
    assert!(!copy.carried, "wanted carried false with automationLock on");
    assert_eq!(lanes_on(&after, TWO), (vec![], vec![]), "wanted no lane added to track two with automationLock on");
    assert_eq!(after.tracks[ONE].automation, locked.tracks[ONE].automation, "wanted the source's lanes untouched under the lock");
}

#[test]
fn a_copied_sidechain_keyed_from_its_new_track_is_unwired_and_its_source_keeps_its_key() {
    let before = song(vec![with(vec![keyed(TWO)]), plain()]);
    let (after, copy) = copied(&before, &[DELAY], TWO);
    assert_eq!(copy.unwired, 1, "wanted the copy unwired, as track two would key itself");
    assert_eq!(source_of(&after.tracks[TWO].rack[copy.landed.start]), None, "wanted the copy keyed from nothing");
    assert_eq!(source_of(&after.tracks[ONE].rack[DELAY]), Some(TWO), "wanted the source still keyed from track two");
    let kept = song(vec![with(vec![keyed(THREE)]), plain(), plain()]);
    let (after, copy) = copied(&kept, &[DELAY], TWO);
    assert_eq!(copy.unwired, 0, "wanted nothing unwired when the key is another track");
    assert_eq!(source_of(&after.tracks[TWO].rack[copy.landed.start]), Some(THREE), "wanted the copy still keyed from track three");
}

#[test]
fn copy_and_paste_onto_an_audio_track_gives_what_a_grip_dragged_onto_it_gives() {
    let mut project = automated(false);
    project.tracks[TWO] = Track { name: String::from("two"), ..Track::audio() };
    project.identify();
    let mut pasted = open(&project, CORE_ROW);
    let rack = rack_rect(&mut pasted);
    pick_only(&mut pasted, rack, &UNPICKED);
    command(&mut pasted, 'c', false);
    click(&mut pasted, tile(TWO));
    command(&mut pasted, 'v', false);
    let mut dragged = open(&project, CORE_ROW);
    pick_only(&mut dragged, rack, &UNPICKED);
    drag(&mut dragged, grip(rack, DELAY), track_row(TWO));
    let (expected, _) = copied(&project, &PICKED, TWO);
    let mut wanted = open(&expected, CORE_ROW);
    assert_eq!(tracks_unnamed(&mut dragged), tracks_unnamed(&mut wanted), "wanted the drag to copy the delay and EQ with their lanes onto the audio track");
    assert_eq!(tracks_unnamed(&mut pasted), tracks_unnamed(&mut dragged), "wanted copy and paste onto the audio track to give the same rows and lanes as the drag");
}

#[test]
fn a_grip_dropped_on_another_track_copies_every_picked_row_there_in_one_undo_step() {
    let project = three_tracks();
    let mut app = open(&project, CORE_ROW);
    let rack = rack_rect(&mut app);
    pick_only(&mut app, rack, &UNPICKED);
    let before = tracks_read(&mut app);
    let source = track_read(&mut app, ONE);
    drag(&mut app, grip(rack, DELAY), track_row(TWO));
    let (once, _) = copied(&project, &PICKED, TWO);
    assert_eq!(tracks_unnamed(&mut app), tracks_unnamed(&mut open(&once, CORE_ROW)), "wanted the delay's grip, the delay and EQ picked, to copy both to track two");
    assert_eq!(track_read(&mut app, ONE), source, "wanted track one untouched, ids and lanes included");
    assert_eq!(session(&mut app).get("open").and_then(Json::as_i64), Some(CORE_ROW as i64), "wanted the open face left on the Core");
    let first = tracks_read(&mut app);
    drag(&mut app, grip(rack, DELAY), track_row(THREE));
    let (twice, _) = copied(&once, &PICKED, THREE);
    assert_eq!(tracks_unnamed(&mut app), tracks_unnamed(&mut open(&twice, CORE_ROW)), "wanted the picks kept through the first drag, so a second copies the delay and EQ to track three");
    let second = tracks_read(&mut app);
    undo(&mut app);
    assert_eq!(tracks_read(&mut app), first, "wanted one undo to take back only the second copy");
    undo(&mut app);
    assert_eq!(tracks_read(&mut app), before, "wanted a second undo to give the tracks back as they were before any copy");
    redo(&mut app);
    assert_eq!(tracks_read(&mut app), first, "wanted a redo to repeat the first copy exactly, ids included");
    redo(&mut app);
    assert_eq!(tracks_read(&mut app), second, "wanted a second redo to repeat the second copy exactly");
}

#[test]
fn a_grip_of_an_unpicked_row_copies_that_row_alone_while_others_are_picked() {
    let project = three_tracks();
    let mut app = open(&project, CORE_ROW);
    let rack = rack_rect(&mut app);
    pick_only(&mut app, rack, &[MIDI_ROW, CORE_ROW, DELAY]);
    let source = track_read(&mut app, ONE);
    drag(&mut app, grip(rack, DELAY), track_row(TWO));
    let (alone, _) = copied(&project, &[DELAY], TWO);
    assert_eq!(tracks_unnamed(&mut app), tracks_unnamed(&mut open(&alone, CORE_ROW)), "wanted the unpicked delay's grip to copy the delay alone, the reverb and EQ picked left where they were");
    assert_eq!(track_read(&mut app, ONE), source, "wanted track one untouched");
}

#[test]
fn copyable_matches_the_add_menu_offering_the_kind_with_room_for_its_times() {
    let source = with(vec![delay(), effect(Kind::Reverb), parallel([1, 1]), effect(Kind::Eq), effect(Kind::Utility)]);
    let needs: Vec<(usize, usize)> = vec![(DELAY, TIMES), (REVERB, 1), (4, 3), (5, 1), (6, 1)];
    for filler in [0, 1, 2, 3] {
        let full = |rack: Vec<Row>| -> Vec<Row> {
            let free = room(&rack);
            let fill = free.saturating_sub(filler);
            rack.into_iter().chain((0..fill).map(|_| effect(Kind::Utility))).collect()
        };
        let mut project = song(vec![source.clone(), full(with(vec![effect(Kind::Chorus)])), full(Vec::new())]);
        project.tracks[THREE].audio = true;
        project.master.rack = full(project.master.rack.clone());
        project.sends[0].rack = full(project.sends[0].rack.clone());
        let hosts = [Host::Track(ONE), Host::Track(TWO), Host::Track(THREE), Host::Send(0), Host::Master];
        for to in hosts {
            for &(row, need) in &needs {
                let kind = project.tracks[ONE].rack[row].row_kind().expect("wanted an effect row");
                let offered = to != Host::Track(ONE) && project.cores(to).holds(kind, false) && room(project.rack(to)) >= need;
                assert_eq!(project.copyable(Host::Track(ONE), &[row], to), offered, "wanted row {row}, needing {need} rows, copyable to {to:?} with {} rows free exactly when the add menu offers its kind there with room for it", room(project.rack(to)));
            }
        }
    }
}

#[test]
fn a_write_copies_rows_to_another_rack_as_copy_rows_does_and_undoes_and_redoes() {
    let project = automated(false);
    let mut app = open(&project, CORE_ROW);
    let before = tracks_read(&mut app);
    let source = track_read(&mut app, ONE);
    let one = copy_write(&mut app, "tracks/1/rack", r#""tracks/0/rack/2""#);
    assert!(!one.failed && one.text.contains(COPIED) && one.text.contains("tracks/1/rack/3") && one.text.contains(SOURCE_UNCHANGED), "wanted the delay copied to tracks/1/rack/3 with the source unchanged, got {}", one.text);
    let (expected, _) = copied(&project, &[DELAY], TWO);
    assert_eq!(tracks_unnamed(&mut app), tracks_unnamed(&mut open(&expected, CORE_ROW)), "wanted the write to copy the delay as copy_rows does, lanes included");
    assert_eq!(track_read(&mut app, ONE), source, "wanted track one untouched");
    let after = tracks_read(&mut app);
    let undone = call(&mut app, "undo", "{}");
    assert!(!undone.failed, "wanted the copy undone, got {}", undone.text);
    assert_eq!(tracks_read(&mut app), before, "wanted one undo to give the target back exactly");
    let redone = call(&mut app, "redo", "{}");
    assert!(!redone.failed, "wanted the copy redone, got {}", redone.text);
    assert_eq!(tracks_read(&mut app), after, "wanted the redo to repeat the copy exactly, ids included");
    let mut app = open(&project, CORE_ROW);
    let listed = copy_write(&mut app, "tracks/1/rack", r#"["tracks/0/rack/4","tracks/0/rack/2"]"#);
    assert!(!listed.failed && listed.text.contains("tracks/1/rack/3 to tracks/1/rack/4"), "wanted the delay and EQ copied together to tracks/1/rack/3 and 4, got {}", listed.text);
    let (expected, _) = copied(&project, &PICKED, TWO);
    assert_eq!(tracks_unnamed(&mut app), tracks_unnamed(&mut open(&expected, CORE_ROW)), "wanted a list copied as copy_rows copies it");
    let mut app = open(&project, CORE_ROW);
    let mixed = copy_write(&mut app, "tracks/1/rack", r#"["tracks/0/rack/1","tracks/0/rack/4"]"#);
    assert!(!mixed.failed && mixed.text.contains(LEFT_OUT), "wanted the Core left out and the EQ copied, got {}", mixed.text);
    let (expected, _) = copied(&project, &[EQ], TWO);
    assert_eq!(tracks_unnamed(&mut app), tracks_unnamed(&mut open(&expected, CORE_ROW)), "wanted only the EQ copied of a mixed list");
}

#[test]
fn a_write_copy_is_refused_for_its_own_rack_two_racks_no_effect_or_no_room() {
    let mut app = open(&two_tracks(), CORE_ROW);
    let tracks = tracks_read(&mut app);
    let refusals = [
        ("tracks/0/rack", r#""tracks/0/rack/2""#, OWN_RACK),
        ("tracks/0/rack", r#"["tracks/0/rack/2","tracks/0/rack/4"]"#, OWN_RACK),
        ("tracks/1/rack", r#"["tracks/0/rack/2","tracks/1/rack/2"]"#, ONE_RACK),
        ("tracks/1/rack", r#"["tracks/0/rack/0","tracks/0/rack/1"]"#, NO_EFFECT),
        ("tracks/1/rack", r#""tracks/0/rack/1""#, NO_EFFECT),
    ];
    for (to, rows, says) in refusals {
        let reply = copy_write(&mut app, to, rows);
        assert!(reply.failed && reply.text.contains(says), "wanted copy {rows} to {to} refused, saying {says}, got {}", reply.text);
    }
    assert_eq!(tracks_read(&mut app), tracks, "wanted the tracks unchanged by every refused copy");
    let short_by_one = with((2..RACK_ROWS - 1).map(|_| effect(Kind::Utility)).collect());
    let mut app = open(&song(vec![with(vec![delay()]), short_by_one]), CORE_ROW);
    let tracks = tracks_read(&mut app);
    let reply = copy_write(&mut app, "tracks/1/rack", r#""tracks/0/rack/2""#);
    assert!(reply.failed && reply.text.contains(NO_ROOM), "wanted a delay counted {TIMES} times refused where one row is free, saying {NO_ROOM}, got {}", reply.text);
    assert_eq!(tracks_read(&mut app), tracks, "wanted the tracks unchanged by the refused copy");
}
