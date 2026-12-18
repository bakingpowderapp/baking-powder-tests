use bp::app::{App, Event};
use bp::audio::Renderer;
use bp::draw::{Fill, Rect, Tone};
use bp::face;
use bp::json::{self, Json};
use bp::keyboard::{DEFAULT_OCTAVE, Key, pitch};
use bp::project::{Project, Track};
use support::{BLOCK, SAMPLE_RATE, WIDTH, beat_frame, call, centre};

const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const PITCH: i32 = TILE - BORDER;
const TALL: i32 = 1200;
const STEP: usize = 2;
const RECORD_BUTTON: usize = 3;
const CHORD_BUTTON: usize = 11;
const HOLD_BUTTON: usize = 12;
const STAGE_H: i32 = face::H - 2 * face::FRAME + BORDER;
const PALETTE_SCALE: f64 = 1.4;
const FIRST_HEADER: (f64, f64) = (70.0, 69.0);
const FIRST: usize = 0;
const SECOND: usize = 1;
const THIRD: usize = 2;
const FOURTH: usize = 3;
const ON_FIRST: char = 'a';
const ON_SECOND: char = 'h';
const ON_THIRD: char = 'j';
const LOOP_END: f64 = 4.0;

type Heard = (i64, f64, f64);

fn opened(tracks: Vec<Track>, extra: &str) -> (App, Renderer) {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, track) in tracks.into_iter().enumerate() {
        project.add_track_outside(at, track);
    }
    let text = format!("{{\"project\":{},\"keyboard\":true,\"palette\":false,\"selected\":{FIRST}{extra}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    let renderer = app.audio_started(SAMPLE_RATE, BLOCK, BLOCK as u32);
    app.draw(WIDTH, TALL);
    app.take_requests();
    (app, renderer)
}

fn named(name: &str) -> Track {
    Track { name: String::from(name), ..Track::blank() }
}

fn two() -> (App, Renderer) {
    opened(vec![named("A"), named("B")], "")
}

fn rail_wash(fills: &[Fill]) -> Option<Rect> {
    fills.iter().find(|fill| fill.tone == Tone::Ink375 && fill.rect.y < RAIL && fill.rect.h >= 30).map(|fill| fill.rect)
}

fn button(app: &mut App, index: usize) -> Rect {
    let mut found: Vec<Rect> = Vec::new();
    for x in (0..WIDTH).step_by(STEP) {
        app.event(Event::Move { x, y: RAIL / 2 });
        if let Some(rect) = rail_wash(app.draw(WIDTH, TALL))
            && found.last() != Some(&rect)
        {
            found.push(rect);
        }
        if let Some(rect) = found.get(index) {
            return *rect;
        }
    }
    panic!("wanted button {index} across the header, found {found:?}");
}

fn lit(app: &mut App, rect: Rect) -> bool {
    app.draw(WIDTH, TALL).iter().any(|fill| fill.tone == Tone::Ink100 && fill.rect == rect)
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.draw(WIDTH, TALL);
}

fn tile(slot: usize) -> (i32, i32) {
    (TILE / 2, RAIL + slot as i32 * PITCH + 2 * BORDER)
}

fn first_chord() -> (i32, i32) {
    let top = TALL - STAGE_H;
    (BORDER + (FIRST_HEADER.0 * PALETTE_SCALE) as i32, top + (FIRST_HEADER.1 * PALETTE_SCALE) as i32)
}

fn advance(app: &mut App, renderer: &mut Renderer, beats: usize) {
    let frames = beat_frame(beats);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let mut done = 0;
    while done < frames {
        let n = BLOCK.min(frames - done);
        renderer.render(&mut l[..n], &mut r[..n]);
        done += n;
        app.tick(n as f32 / SAMPLE_RATE as f32);
    }
}

fn down(app: &mut App, key: char) {
    app.event(Event::Key { key: Key::Char(key), shift: false, command: false, repeat: false });
}

fn up(app: &mut App, key: char) {
    app.event(Event::KeyUp { key: Key::Char(key) });
}

fn played(app: &mut App, renderer: &mut Renderer, key: char) {
    down(app, key);
    advance(app, renderer, 1);
    up(app, key);
    advance(app, renderer, 1);
}

fn stopped(app: &mut App) {
    app.event(Event::Key { key: Key::Space, shift: false, command: false, repeat: false });
}

fn struck(key: char) -> i64 {
    i64::from(pitch(key, DEFAULT_OCTAVE).unwrap_or_else(|| panic!("wanted {key} to play a note")))
}

fn number(json: &Json, key: &str, at: usize) -> f64 {
    json.get(key).or_else(|| json.as_array().and_then(|fields| fields.get(at))).and_then(Json::as_f64).unwrap_or(0.0)
}

fn heard(app: &mut App, track: usize) -> Vec<Heard> {
    let args = format!(r#"{{"path":"tracks/{track}/clips","notes":true}}"#);
    let reply = call(app, "read", &args);
    assert!(!reply.failed, "wanted read {args} answered, got {}", reply.text);
    let clips = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted read {args} to answer JSON, got {}", reply.text));
    let mut notes: Vec<Heard> = clips
        .as_array()
        .unwrap_or(&[])
        .iter()
        .flat_map(|clip| {
            let start = number(clip, "startBeat", 0);
            clip.get("notes").and_then(Json::as_array).unwrap_or(&[]).iter().map(move |note| {
                let begins = start + number(note, "startBeat", 1);
                (number(note, "pitch", 0) as i64, begins, begins + number(note, "lengthBeats", 2))
            }).collect::<Vec<Heard>>()
        })
        .collect();
    notes.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    notes
}

fn pitches(app: &mut App, track: usize) -> Vec<i64> {
    heard(app, track).into_iter().map(|(pitch, _, _)| pitch).collect()
}

fn recording(app: &mut App) -> (Rect, Rect) {
    let record = button(app, RECORD_BUTTON);
    (record, button(app, HOLD_BUTTON))
}

fn chords_shown(app: &mut App) {
    let chord = button(app, CHORD_BUTTON);
    click(app, centre(chord));
    assert!(lit(app, chord), "wanted CHORD lit once pressed, the palette shown");
}

fn held(app: &mut App, hold: Rect) {
    click(app, centre(hold));
    assert!(lit(app, hold), "wanted HOLD lit once pressed");
}

#[test]
fn the_record_light_stays_on_while_the_selection_moves_from_track_to_track_mid_take() {
    let (mut app, mut renderer) = two();
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    assert!(lit(&mut app, record), "wanted Record lit once pressed on A");
    advance(&mut app, &mut renderer, 1);
    click(&mut app, tile(SECOND));
    assert!(lit(&mut app, record), "wanted Record still lit once B is selected, recording carrying on");
    click(&mut app, tile(FIRST));
    assert!(lit(&mut app, record), "wanted Record still lit once A is selected again");
    click(&mut app, centre(record));
    assert!(!lit(&mut app, record), "wanted Record unlit once pressed again");
}

#[test]
fn notes_struck_before_the_selection_moves_land_on_the_track_left_behind_and_those_after_on_the_newly_selected_track() {
    let (mut app, mut renderer) = two();
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    click(&mut app, tile(SECOND));
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (vec![(struck(ON_FIRST), 1.0, 2.0)], vec![(struck(ON_SECOND), 3.0, 4.0)]), "wanted {ON_FIRST}, struck on A over beats 1 to 2, to land on A and {ON_SECOND}, struck on B over beats 3 to 4 once B was selected, to land on B; got A's notes then B's as (pitch, start, end)");
}

#[test]
fn a_track_selected_again_mid_take_carries_on_its_own_take_beside_the_notes_it_took_before() {
    let (mut app, mut renderer) = two();
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    click(&mut app, tile(SECOND));
    played(&mut app, &mut renderer, ON_SECOND);
    click(&mut app, tile(FIRST));
    played(&mut app, &mut renderer, ON_THIRD);
    click(&mut app, centre(record));
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (vec![(struck(ON_FIRST), 1.0, 2.0), (struck(ON_THIRD), 5.0, 6.0)], vec![(struck(ON_SECOND), 3.0, 4.0)]), "wanted A to keep {ON_FIRST} and take {ON_THIRD} once selected again, and B to take {ON_SECOND} between; got A's notes then B's");
}

#[test]
fn a_key_held_while_the_selection_moves_lands_on_its_own_track_for_the_whole_span_it_sounded_there() {
    let (mut app, mut renderer) = two();
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    down(&mut app, ON_FIRST);
    advance(&mut app, &mut renderer, 1);
    click(&mut app, tile(SECOND));
    advance(&mut app, &mut renderer, 1);
    up(&mut app, ON_FIRST);
    advance(&mut app, &mut renderer, 1);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (vec![(struck(ON_FIRST), 1.0, 3.0)], Vec::new()), "wanted {ON_FIRST}, pressed on A at beat 1 and let go at beat 3 after B was selected at beat 2, to land on A over beats 1 to 3, the span it sounded there, and nothing on B; got A's notes then B's");
}

#[test]
fn a_key_held_by_hold_while_the_selection_moves_lands_on_its_own_track_until_the_next_key_lets_it_go() {
    let (mut app, mut renderer) = two();
    let (record, hold) = recording(&mut app);
    held(&mut app, hold);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    click(&mut app, tile(SECOND));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (vec![(struck(ON_FIRST), 1.0, 4.0)], vec![(struck(ON_SECOND), 4.0, 6.0)]), "wanted {ON_FIRST}, struck on A at beat 1 and held by HOLD until {ON_SECOND} was struck on B at beat 4, to land on A over beats 1 to 4, and {ON_SECOND}, held until Stop at beat 6, on B; got A's notes then B's");
}

#[test]
fn a_chord_latched_on_one_track_while_the_selection_moves_lands_there_until_it_is_let_go_and_never_on_the_track_selected() {
    let (mut app, mut renderer) = two();
    let (record, hold) = recording(&mut app);
    held(&mut app, hold);
    chords_shown(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    click(&mut app, first_chord());
    advance(&mut app, &mut renderer, 1);
    click(&mut app, tile(SECOND));
    advance(&mut app, &mut renderer, 1);
    click(&mut app, centre(hold));
    advance(&mut app, &mut renderer, 1);
    stopped(&mut app);
    let (first, second) = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert!(first.len() >= 3, "wanted the chord latched on A at beat 1 to land on A, got {first:?}");
    assert!(first.iter().all(|&(_, start, end)| (start, end) == (1.0, 3.0)), "wanted every note of the chord latched on A at beat 1 and let go by HOLD at beat 3, after B was selected at beat 2, to land on A over beats 1 to 3, got {first:?}");
    assert_eq!(second, Vec::new(), "wanted nothing on B, which never sounded the chord");
}

#[test]
fn an_audio_or_group_track_selected_mid_take_takes_nothing_while_recording_carries_on_to_the_next_note_track() {
    let (mut app, mut renderer) = opened(vec![named("A"), Track { name: String::from("Wave"), ..Track::audio() }, Track { name: String::from("Bus"), ..Track::group() }, named("B")], "");
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    click(&mut app, tile(SECOND));
    assert!(lit(&mut app, record), "wanted Record still lit with the audio track selected");
    played(&mut app, &mut renderer, ON_SECOND);
    click(&mut app, tile(THIRD));
    assert!(lit(&mut app, record), "wanted Record still lit with the group track selected");
    played(&mut app, &mut renderer, ON_SECOND);
    click(&mut app, tile(FOURTH));
    played(&mut app, &mut renderer, ON_THIRD);
    stopped(&mut app);
    let landed = [heard(&mut app, FIRST), heard(&mut app, SECOND), heard(&mut app, THIRD), heard(&mut app, FOURTH)];
    assert_eq!(landed, [vec![(struck(ON_FIRST), 1.0, 2.0)], Vec::new(), Vec::new(), vec![(struck(ON_THIRD), 7.0, 8.0)]], "wanted {ON_FIRST} on A, nothing on the audio or group track, which sound no notes, and {ON_THIRD}, struck once B was selected, on B; got each track's notes in order");
}

#[test]
fn record_pressed_on_an_audio_track_lights_and_records_on_the_note_track_selected_next() {
    let (mut app, mut renderer) = opened(vec![Track { name: String::from("Wave"), ..Track::audio() }, named("B")], "");
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    assert!(lit(&mut app, record), "wanted Record lit once pressed with the audio track selected");
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    click(&mut app, tile(SECOND));
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (Vec::new(), vec![(struck(ON_SECOND), 3.0, 4.0)]), "wanted nothing on the audio track and {ON_SECOND}, struck once B was selected, on B; got the audio track's notes then B's");
}

#[test]
fn a_key_held_by_hold_on_another_track_never_lands_on_the_track_whose_take_opens_while_it_sounds() {
    let (mut app, mut renderer) = two();
    let (record, hold) = recording(&mut app);
    held(&mut app, hold);
    down(&mut app, ON_FIRST);
    up(&mut app, ON_FIRST);
    click(&mut app, tile(SECOND));
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (pitches(&mut app, FIRST), pitches(&mut app, SECOND));
    assert_eq!(landed, (Vec::new(), vec![struck(ON_SECOND)]), "wanted {ON_FIRST}, held by HOLD on A before Record was pressed on B, to land nowhere, and only {ON_SECOND}, struck on B, on B; got A's pitches then B's");
}

#[test]
fn a_chord_latched_on_another_track_never_lands_on_the_track_whose_take_opens_while_it_sounds() {
    let (mut app, mut renderer) = two();
    let (record, hold) = recording(&mut app);
    held(&mut app, hold);
    chords_shown(&mut app);
    click(&mut app, first_chord());
    click(&mut app, tile(SECOND));
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (pitches(&mut app, FIRST), pitches(&mut app, SECOND));
    assert_eq!(landed, (Vec::new(), vec![struck(ON_SECOND)]), "wanted the chord latched on A before Record was pressed on B to land nowhere, and only {ON_SECOND}, struck on B, on B; got A's pitches then B's");
}

#[test]
fn a_key_held_by_hold_on_the_track_record_is_pressed_on_starts_its_take() {
    let (mut app, mut renderer) = two();
    let (record, hold) = recording(&mut app);
    held(&mut app, hold);
    down(&mut app, ON_FIRST);
    up(&mut app, ON_FIRST);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 2);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (vec![(struck(ON_FIRST), 0.0, 2.0)], Vec::new()), "wanted {ON_FIRST}, held by HOLD on A as Record was pressed there, to land on A from beat 0 until Stop at beat 2; got A's notes then B's");
}

#[test]
fn deleting_the_recording_track_lands_its_notes_nowhere_and_recording_carries_on_on_the_track_selected_in_its_place() {
    let (mut app, mut renderer) = two();
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    app.event(Event::Key { key: Key::Delete, shift: false, command: false, repeat: false });
    let name = call(&mut app, "read", r#"{"path":"tracks/0/name"}"#).text;
    assert_eq!(name.trim(), "\"B\"", "wanted A deleted and B at tracks/0");
    assert!(lit(&mut app, record), "wanted Record still lit once A is deleted, B selected in its place");
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = heard(&mut app, FIRST);
    assert_eq!(landed, vec![(struck(ON_SECOND), 3.0, 4.0)], "wanted only {ON_SECOND}, struck on B once A was deleted, on B, and nothing of A's take; got B's notes");
}

#[test]
fn a_track_inserted_above_the_recording_track_mid_take_leaves_the_take_on_its_own_track() {
    let (mut app, mut renderer) = two();
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 1);
    played(&mut app, &mut renderer, ON_FIRST);
    let reply = call(&mut app, "write", r#"{"path":"tracks/0","insert":{"name":"Z"}}"#);
    assert!(!reply.failed, "wanted the insert taken, got {}", reply.text);
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND), heard(&mut app, THIRD));
    assert_eq!(landed, (Vec::new(), vec![(struck(ON_FIRST), 1.0, 2.0), (struck(ON_SECOND), 3.0, 4.0)], Vec::new()), "wanted both notes on A, now at tracks/1, and nothing on the inserted track or B; got each track's notes in order");
}

#[test]
fn a_key_held_across_the_loop_and_a_selection_change_lands_on_its_own_track_split_at_the_loop_as_it_sounded() {
    let (mut app, mut renderer) = opened(vec![named("A"), named("B")], &format!(",\"loopStartBeat\":0,\"loopEndBeat\":{LOOP_END}"));
    let (record, _) = recording(&mut app);
    click(&mut app, centre(record));
    advance(&mut app, &mut renderer, 2);
    down(&mut app, ON_FIRST);
    advance(&mut app, &mut renderer, 1);
    click(&mut app, tile(SECOND));
    advance(&mut app, &mut renderer, 2);
    up(&mut app, ON_FIRST);
    played(&mut app, &mut renderer, ON_SECOND);
    stopped(&mut app);
    let landed = (heard(&mut app, FIRST), heard(&mut app, SECOND));
    assert_eq!(landed, (vec![(struck(ON_FIRST), 0.0, 1.0), (struck(ON_FIRST), 2.0, LOOP_END)], vec![(struck(ON_SECOND), 1.0, 2.0)]), "wanted {ON_FIRST}, pressed on A at beat 2 and let go at beat 1 of the next pass after B was selected at beat 3, to land on A over beats 2 to 4 and 0 to 1, and {ON_SECOND}, struck on B over beats 1 to 2, on B; got A's notes then B's");
}

