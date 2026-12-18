use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::Rect;
use bp::face::{CELL, H, PITCH};
use bp::fx::{self, Kind, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Aim, Bus, CHAINS, Curve, Host, LaneLfo, Node, Project, RACK_ROWS, Row, Track, group};
use support::{CORE_ROW, HEIGHT, LEVEL, WIDTH, call, core, effect, face_rect, midi, painted};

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

fn undo(app: &mut App) {
    app.event(Event::Key { key: Key::Char('z'), shift: false, command: true, repeat: false });
    app.event(Event::KeyUp { key: Key::Char('z') });
    app.draw(WIDTH, HEIGHT);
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
fn a_grip_dropped_on_another_track_hands_it_the_row_in_one_undo_step() {
    let project = two_tracks();
    let mut app = open(&project, CORE_ROW);
    let before = tracks_read(&mut app);
    let rack = rack_rect(&mut app);
    drag(&mut app, grip(rack, DELAY), track_row(TWO));
    let mut expected = open(&handed(&project, DELAY, TWO), CORE_ROW);
    assert_eq!(tracks_read(&mut app), tracks_read(&mut expected), "wanted the delay's grip dropped on track two to leave the tracks as hand_row does");
    undo(&mut app);
    assert_eq!(tracks_read(&mut app), before, "wanted one undo to give the tracks back as they were");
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
