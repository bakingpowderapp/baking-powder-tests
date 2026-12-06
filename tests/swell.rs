use bp::app::{App, Event, Opened, Request};
use bp::arp::{Arp, Articulation};
use bp::audio::Tail;
use bp::core::Params as CoreParams;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{LABEL_SCALE, READOUT_SCALE};
use bp::font;
use bp::fx::params::{Delay, DelayMode, Utility};
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Automation, Clip, Note, Project, Return, Row, SEND_COUNT, TICKS_PER_BEAT, Track, VELOCITY, beats};
use bp::wav::Wave;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{bounce, call, centre, core_layer, midi};

const SONG: &str = "/swell/songs/song.json";
const WIDE: i32 = 1900;
const TALL: i32 = 1400;
const RAIL: i32 = 45;
const TEXT_SCALE: i32 = 2;
const CELL_GAP_MOST: i32 = 64;
const AWAY: (i32, i32) = (5, 700);
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(120);
const LOOP: (i32, i32) = (4 * TICKS_PER_BEAT, 8 * TICKS_PER_BEAT);
const LOOP_SPELLED: &str = "1 BAR";
const ASKED: (f64, f64) = (2.0, 5.0);
const HELD_BEATS: i32 = 12;
const CORE_LEVEL: f64 = 0.5;
const ECHO_MS: f64 = 250.0;
const ECHO_FEEDBACK: f64 = 0.5;
const PROCESSING_DB: f64 = -9.0;
const MASTER_GAIN: f32 = 0.5;
const GROUP_GAIN: f32 = 0.5;
const SEND_LEVEL: f32 = 0.7;
const EXPORT_RATE: f64 = 48_000.0;
const SECONDS_PER_MINUTE: f64 = 60.0;
const MOST_TRACKS: usize = 64;
const LANE_X: i32 = 156;
const BEAT_PX: i32 = 30;
const SECOND_LANE_Y: i32 = 215;
const SWEEP: (f64, f64) = (4.03, 7.5);
const FIRST: &str = "Swell 1";
const SECOND: &str = "Swell 2";
const BOUNCED: &str = "Master Bounce";
const SWELL: &str = "SWELL";
const BOUNCE: &str = "BOUNCE";
const SWELL_DESC: &str = "Renders the selection or loop onto a new track through a full-wet reverb, without master, sends or its group; shape it, then PRINT";

fn held(name: &str) -> Track {
    let mut patch = CoreParams::DEFAULT;
    patch.amp.sustain = 1.0;
    let note = Note { pitch: 60, start: 0.0, length: HELD_BEATS as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let clip = Clip { start: 0, length: HELD_BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None };
    Track { name: String::from(name), rack: vec![midi(Arp::DEFAULT), Row::Core(core_layer(CORE_LEVEL, patch))], clips: vec![clip], ..Track::blank() }
}

fn member(name: &str) -> Track {
    Track { inside: true, ..held(name) }
}

fn soloed(track: Track) -> Track {
    Track { solo: true, ..track }
}

fn utility(gain_db: f64) -> Row {
    Row::Effect(Slot { params: Params::Utility(Utility { gain_db, ..Utility::DEFAULT }), ..Slot::new(Kind::Utility) })
}

fn echo() -> Row {
    Row::Effect(Slot { params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, feedback: ECHO_FEEDBACK, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn group(name: &str) -> Track {
    Track { name: String::from(name), gain: GROUP_GAIN, rack: vec![utility(PROCESSING_DB)], ..Track::group() }
}

fn song(tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    for track in tracks {
        let (at, inside) = (project.tracks.len(), track.inside);
        assert!(project.add_track_outside(at, track), "wanted room for every track of the song");
        project.tracks[at].inside = inside;
    }
    project
}

fn crowded(count: usize) -> Project {
    let mut tracks = vec![held("lead")];
    tracks.extend((1..count).map(|_| Track::blank()));
    song(tracks)
}

fn document(project: &Project, range: Option<(i32, i32)>) -> String {
    let mut document = project.to_json();
    if let Json::Object(fields) = &mut document {
        fields.push((String::from("waves"), Json::Array(Vec::new())));
        if let Some((start, end)) = range {
            fields.push((String::from("loopStartBeat"), Json::Number(beats(start))));
            fields.push((String::from("loopEndBeat"), Json::Number(beats(end))));
        }
    }
    document.write()
}

fn open_text(text: &str) -> App {
    let mut app = App::new();
    app.draw(WIDE, TALL);
    let opened = app.opened(String::from(SONG), Some(text), None);
    assert_eq!(opened, Opened::Project, "wanted the song to open");
    painted(&mut app);
    app.take_requests();
    app
}

fn open(project: &Project, range: Option<(i32, i32)>) -> App {
    open_text(&document(project, range))
}

fn painted(app: &mut App) -> Vec<Fill> {
    app.draw(WIDE, TALL).to_vec()
}

fn spelled(text: &str, tone: Tone, scale: i32) -> Vec<Rect> {
    let mut list = DrawList::new();
    list.text(0, 0, text, tone, scale);
    list.fills().iter().map(|fill| fill.rect).collect()
}

fn written(fills: &[Fill], text: &str, tone: Tone, scale: i32) -> Vec<Rect> {
    let runs = spelled(text, tone, scale);
    let Some(&anchor) = runs.first() else {
        return Vec::new();
    };
    let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == tone).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
    let mut found: Vec<Rect> = inked
        .iter()
        .filter(|&&(_, _, w, h)| (w, h) == (anchor.w, anchor.h))
        .filter(|&&(x, y, _, _)| runs.iter().all(|run| inked.contains(&(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h))))
        .map(|&(x, y, _, _)| Rect::new(x - anchor.x, y - anchor.y, font::width(text, scale), font::GLYPH_H * scale))
        .collect();
    found.sort_by_key(|rect| (rect.y, rect.x));
    found
}

fn header_word(app: &mut App, word: &str) -> Option<Rect> {
    written(&painted(app), word, Tone::Ink100, TEXT_SCALE).into_iter().find(|rect| rect.y < RAIL)
}

fn park(app: &mut App) {
    app.event(Event::Move { x: AWAY.0, y: AWAY.1 });
}

fn press(app: &mut App, rect: Rect) {
    let (x, y) = centre(rect);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    park(app);
}

fn press_word(app: &mut App, word: &str) {
    let cell = header_word(app, word).unwrap_or_else(|| panic!("wanted {word} in the header"));
    press(app, cell);
}

fn command(app: &mut App, letter: char, shift: bool) {
    app.event(Event::Key { key: Key::Char(letter), shift, command: true, repeat: false });
}

fn sweep(app: &mut App, (from_beat, to_beat): (f64, f64), y: i32) {
    let (from, to) = (LANE_X + (from_beat * f64::from(BEAT_PX)).round() as i32, LANE_X + (to_beat * f64::from(BEAT_PX)).round() as i32);
    app.event(Event::Down { x: from, y, clicks: 1 });
    app.event(Event::Move { x: to, y });
    app.event(Event::Up { x: to, y });
    park(app);
}

fn landed(app: &mut App, done: impl Fn(&Project) -> bool) -> Project {
    let started = Instant::now();
    loop {
        app.tick(TICK);
        let remembered = app.take_requests().into_iter().filter_map(|request| if let Request::Remember { json } = request { Some(json) } else { None }).next_back();
        let project = remembered.and_then(|text| json::parse(&text)).and_then(|session| session.get("project").and_then(Project::from_json));
        if let Some(project) = project.filter(|project| done(project)) {
            return project;
        }
        assert!(started.elapsed() < PATIENCE, "wanted the render landed within {PATIENCE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn grown(app: &mut App, before: usize) -> Project {
    landed(app, |project| project.tracks.len() > before)
}

struct Saved {
    project: Project,
    waves: Vec<Arc<Wave>>,
    document: Json,
}

fn saved(app: &mut App) -> Saved {
    command(app, 's', false);
    let text = app
        .take_requests()
        .into_iter()
        .find_map(|request| match request {
            Request::Write { json, .. } | Request::SaveAs { json, .. } => Some(json),
            _ => None,
        })
        .expect("wanted the song offered for saving after Cmd+S");
    let document = json::parse(&text).expect("wanted the saved song to parse");
    let project = Project::from_json(&document).expect("wanted the saved song to read");
    let waves = document.get("waves").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(Wave::from_json).map(Arc::new).collect();
    Saved { project, waves, document }
}

fn pooled(saved: &Saved, name: &str) -> Arc<Wave> {
    saved.waves.iter().find(|wave| wave.name == name).cloned().unwrap_or_else(|| panic!("wanted {name} in the saved song's waves, found {:?}", saved.waves.iter().map(|wave| wave.name.clone()).collect::<Vec<String>>()))
}

fn named(project: &Project, name: &str) -> usize {
    project.tracks.iter().position(|track| track.name == name).unwrap_or_else(|| panic!("wanted a track named {name}, found {:?}", project.tracks.iter().map(|track| track.name.clone()).collect::<Vec<String>>()))
}

fn rendered(project: &Project, span: (i32, i32)) -> Wave {
    let bytes = bounce(project, &[], span, Tail::Cut).expect("wanted the span rendered");
    Wave::parse(String::from("reference"), String::new(), &bytes).expect("wanted the render to read as a wave")
}

fn unmastered(project: &Project) -> Project {
    let mut unmastered = project.clone();
    unmastered.master = Return::DEFAULT;
    unmastered
}

fn unsent(project: &Project) -> Project {
    let mut unsent = project.clone();
    for track in &mut unsent.tracks {
        track.sends = [0.0; SEND_COUNT];
    }
    unsent
}

fn ungrouped(project: &Project, group: usize) -> Project {
    let mut ungrouped = project.clone();
    let group = &mut ungrouped.tracks[group];
    (group.gain, group.delay_ms, group.mute, group.automation) = (1.0, 0.0, false, Automation::NONE);
    group.rack.clear();
    ungrouped
}

fn swell_of(app: &mut App, project: &Project, range: Option<(i32, i32)>) -> (Project, Arc<Wave>) {
    press_word(app, SWELL);
    let landed = grown(app, project.tracks.len());
    let saved = saved(app);
    assert_eq!(saved.project.tracks, landed.tracks, "wanted the saved song to hold the tracks the swell landed, range {range:?}");
    let wave = pooled(&saved, FIRST);
    (saved.project, wave)
}

fn frames_of(span: (i32, i32), bpm: f64) -> usize {
    (EXPORT_RATE * SECONDS_PER_MINUTE / bpm * beats(span.1 - span.0)).round() as usize
}

fn shown(fills: &[Fill], text: &str, tone: Tone, scale: i32) -> bool {
    !written(fills, text, tone, scale).is_empty()
}

fn unsaid<'a>(fills: &[Fill], desc: &'a str) -> Vec<&'a str> {
    desc.split(' ').filter(|word| !shown(fills, word, Tone::Ink75, LABEL_SCALE)).collect()
}

fn reverb_of(track: &Track) -> Option<(f64, bool, f64)> {
    match track.rack.as_slice() {
        [Row::Effect(slot)] => match &slot.params {
            Params::Reverb(reverb) => Some((slot.wet, slot.bypass, reverb.dry)),
            _ => None,
        },
        _ => None,
    }
}

fn read_number(app: &mut App, path: &str) -> Option<f64> {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    json::parse(&reply.text).and_then(|value| value.as_f64())
}

#[test]
fn swell_shows_beside_bounce_whenever_bounce_does() {
    let song = song(vec![held("lead"), Track::blank()]);
    let mut plain = open(&song, None);
    assert!(header_word(&mut plain, BOUNCE).is_none() && header_word(&mut plain, SWELL).is_none(), "wanted neither BOUNCE nor SWELL with no loop and no time selection");
    let mut looped = open(&song, Some(LOOP));
    let (Some(bounce), Some(swell)) = (header_word(&mut looped, BOUNCE), header_word(&mut looped, SWELL)) else {
        panic!("wanted BOUNCE and SWELL both in the header with a loop set");
    };
    let gap = swell.x - (bounce.x + bounce.w);
    assert!(gap > 0 && gap < CELL_GAP_MOST, "wanted SWELL's word right after BOUNCE's, in the next cell, got {gap} px between them");
    let mut swept = open(&song, None);
    sweep(&mut swept, SWEEP, SECOND_LANE_Y);
    assert!(header_word(&mut swept, BOUNCE).is_some() && header_word(&mut swept, SWELL).is_some(), "wanted BOUNCE and SWELL both in the header with a time selection drawn");
    swept.event(Event::Key { key: Key::Escape, shift: false, command: false, repeat: false });
    assert!(header_word(&mut swept, BOUNCE).is_none() && header_word(&mut swept, SWELL).is_none(), "wanted BOUNCE and SWELL both gone once Escape dropped the selection");
}

#[test]
fn pressing_swell_lands_swell_1_at_the_bottom_with_one_full_wet_reverb_row_over_the_loop() {
    let song = song(vec![held("lead"), Track { rack: vec![midi(Arp::DEFAULT), Row::Core(core_layer(CORE_LEVEL, CoreParams::DEFAULT)), echo()], ..held("pad") }]);
    let mut app = open(&song, Some(LOOP));
    let (project, wave) = swell_of(&mut app, &song, Some(LOOP));
    assert_eq!(project.tracks.len(), song.tracks.len() + 1, "wanted one new track");
    let at = song.tracks.len();
    let track = &project.tracks[at];
    assert!(track.name == FIRST && track.audio && !track.inside, "wanted an audio track named {FIRST} at the bottom, outside any group, got {} {} inside {}", track.kind(), track.name, track.inside);
    assert!(track.swell, "wanted the new track marked as a waiting swell");
    assert!(!track.solo && !track.mute, "wanted the swell neither soloed nor muted when nothing was soloed");
    assert_eq!(reverb_of(track), Some((1.0, false, 0.0)), "wanted one Reverb row, wet 1, not bypassed, dry 0, got rack {:?}", track.rack);
    let clips: Vec<(i32, i32, Option<&str>)> = track.clips.iter().map(|clip| (clip.start, clip.length, clip.file.as_ref().map(|file| file.name.as_str()))).collect();
    assert_eq!(clips, vec![(LOOP.0, LOOP.1 - LOOP.0, Some(FIRST))], "wanted one clip over the loop playing the wave {FIRST}");
    assert_eq!((wave.channels, wave.rate, wave.path.as_deref()), (2, EXPORT_RATE, None), "wanted a stereo 48 kHz wave held in the song, with no file behind it");
    assert_eq!(wave.frames(), frames_of(LOOP, song.bpm), "wanted the swell cut hard at the loop's end, as long as the loop, the echo's ring left out");
}

#[test]
fn the_new_swell_track_is_selected_with_its_clip_picked() {
    let song = song(vec![held("lead"), held("pad")]);
    let mut app = open(&song, Some(LOOP));
    let (project, _) = swell_of(&mut app, &song, Some(LOOP));
    let at = named(&project, FIRST);
    assert_eq!(read_number(&mut app, "selectedTrack"), Some(at as f64), "wanted the swell track, tracks/{at}, selected");
    let reply = call(&mut app, "read", r#"{"path":"selectedClips"}"#);
    let picked: Vec<String> = json::parse(&reply.text).and_then(|value| value.as_array().map(|list| list.iter().filter_map(|item| item.as_str().map(String::from)).collect())).unwrap_or_default();
    assert_eq!(picked, vec![format!("tracks/{at}/clips/0")], "wanted the swell's clip picked, got {}", reply.text);
}

#[test]
fn a_second_swell_takes_the_next_free_number() {
    let song = song(vec![held("lead")]);
    let mut app = open(&song, Some(LOOP));
    press_word(&mut app, SWELL);
    let once = grown(&mut app, song.tracks.len());
    press_word(&mut app, SWELL);
    let twice = grown(&mut app, once.tracks.len());
    let names: Vec<&str> = twice.tracks.iter().skip(song.tracks.len()).map(|track| track.name.as_str()).collect();
    assert_eq!(names, vec![FIRST, SECOND], "wanted the second swell named {SECOND}, below the first");
    assert!(twice.tracks.iter().skip(song.tracks.len()).all(|track| track.swell), "wanted both swells marked as waiting swells");
}

#[test]
fn the_swell_is_rendered_without_the_masters_processing() {
    let mut song = song(vec![held("lead")]);
    song.master = Return { gain: MASTER_GAIN, rack: vec![utility(PROCESSING_DB)], ..Return::DEFAULT };
    let mut app = open(&song, Some(LOOP));
    let (_, wave) = swell_of(&mut app, &song, Some(LOOP));
    let wanted = rendered(&unmastered(&song), LOOP);
    let mastered = rendered(&song, LOOP);
    assert!(mastered.pcm != wanted.pcm, "wanted the master's gain and rack to change the export, so the test can tell");
    assert!(wave.pcm == wanted.pcm, "wanted the swell to hold exactly the loop exported with the master's gain and rack left out, {} frames against {}", wave.frames(), wanted.frames());
}

#[test]
fn the_swell_is_rendered_without_any_send() {
    let mut sends = [0.0; SEND_COUNT];
    sends[0] = SEND_LEVEL;
    sends[1] = SEND_LEVEL;
    let mut song = song(vec![Track { sends, ..held("lead") }]);
    song.sends[0] = Return { rack: vec![echo()], ..Return::DEFAULT };
    song.sends[1] = Return { rack: vec![utility(PROCESSING_DB)], ..Return::DEFAULT };
    let mut app = open(&song, Some(LOOP));
    let (_, wave) = swell_of(&mut app, &song, Some(LOOP));
    let wanted = rendered(&unsent(&song), LOOP);
    assert!(rendered(&song, LOOP).pcm != wanted.pcm, "wanted the sends to change the export, so the test can tell");
    assert!(wave.pcm == wanted.pcm, "wanted the swell to hold exactly the loop exported with every send at 0");
}

#[test]
fn the_swell_is_rendered_without_the_processing_of_the_group_it_lands_in() {
    let song = song(vec![held("lead"), group("band"), soloed(member("kick")), member("snare")]);
    let mut app = open(&song, Some(LOOP));
    let (project, wave) = swell_of(&mut app, &song, Some(LOOP));
    let at = named(&project, FIRST);
    assert!(at == 3 && project.tracks[at].inside, "wanted the swell just below the soloed member, inside its group, got tracks/{at} inside {}", project.tracks[at].inside);
    let wanted = rendered(&ungrouped(&song, 1), LOOP);
    assert!(rendered(&song, LOOP).pcm != wanted.pcm, "wanted the group's gain and rack to change the export, so the test can tell");
    assert!(wave.pcm == wanted.pcm, "wanted the swell to hold exactly the loop exported with the group's fader, delay and rack left out, since it now plays through them");
}

#[test]
fn a_swell_landing_outside_every_group_keeps_each_groups_processing() {
    let song = song(vec![group("band"), member("kick"), member("snare")]);
    let mut app = open(&song, Some(LOOP));
    let (project, wave) = swell_of(&mut app, &song, Some(LOOP));
    let at = named(&project, FIRST);
    assert!(at == song.tracks.len() && !project.tracks[at].inside, "wanted the swell at the bottom, outside the group, with nothing soloed, got tracks/{at} inside {}", project.tracks[at].inside);
    let wanted = rendered(&song, LOOP);
    assert!(rendered(&ungrouped(&song, 0), LOOP).pcm != wanted.pcm, "wanted the group's processing to change the export, so the test can tell");
    assert!(wave.pcm == wanted.pcm, "wanted the swell to keep the processing of a group it does not join");
}

#[test]
fn a_swell_lands_where_a_bounce_lands_and_is_soloed_whenever_a_track_is() {
    let cases: [(&str, Vec<Track>); 5] = [
        ("nothing soloed", vec![held("lead"), held("other"), group("band"), member("kick"), member("snare")]),
        ("a track outside groups soloed", vec![held("lead"), soloed(held("other")), group("band"), member("kick"), member("snare")]),
        ("a group's member soloed", vec![held("lead"), held("other"), group("band"), soloed(member("kick")), member("snare")]),
        ("a group soloed", vec![held("lead"), held("other"), soloed(group("band")), member("kick"), member("snare"), held("last")]),
        ("two tracks soloed", vec![soloed(held("lead")), held("other"), group("band"), soloed(member("kick")), member("snare")]),
    ];
    for (what, tracks) in cases {
        let song = song(tracks);
        let any_solo = song.tracks.iter().any(|track| track.solo);
        let mut bounced = open(&song, Some(LOOP));
        press_word(&mut bounced, BOUNCE);
        let bounced = grown(&mut bounced, song.tracks.len());
        let bounce_at = named(&bounced, BOUNCED);
        let mut app = open(&song, Some(LOOP));
        press_word(&mut app, SWELL);
        let swelled = grown(&mut app, song.tracks.len());
        let at = named(&swelled, FIRST);
        assert_eq!((at, swelled.tracks[at].inside), (bounce_at, bounced.tracks[bounce_at].inside), "wanted the swell to land where a bounce lands with {what}: tracks/{bounce_at}, inside a group {}", bounced.tracks[bounce_at].inside);
        assert_eq!(swelled.tracks[at].solo, any_solo, "wanted the swell soloed exactly when a track was soloed, with {what}");
    }
}

#[test]
fn swelling_a_time_selection_swells_exactly_the_selected_beats() {
    let song = song(vec![held("lead"), Track::blank()]);
    let mut app = open(&song, None);
    sweep(&mut app, SWEEP, SECOND_LANE_Y);
    let (Some(from), Some(until)) = (read_number(&mut app, "selectionStartBeat"), read_number(&mut app, "selectionEndBeat")) else {
        panic!("wanted a time selection drawn by the sweep");
    };
    let span = ((from * f64::from(TICKS_PER_BEAT)).round() as i32, (until * f64::from(TICKS_PER_BEAT)).round() as i32);
    let (project, wave) = swell_of(&mut app, &song, None);
    let clip = &project.tracks[named(&project, FIRST)].clips[0];
    assert_eq!((clip.start, clip.end()), span, "wanted the swell's clip over the selected beats {from} to {until}");
    assert!(wave.pcm == rendered(&song, span).pcm, "wanted the swell to hold the selected beats rendered");
}

#[test]
fn swell_is_one_undo_step_and_redoes() {
    let song = song(vec![held("lead"), held("pad")]);
    let mut app = open(&song, Some(LOOP));
    let before = saved(&mut app);
    let (after, wave) = swell_of(&mut app, &song, Some(LOOP));
    command(&mut app, 'z', false);
    let undone = saved(&mut app);
    assert_eq!(undone.project.tracks, before.project.tracks, "wanted one undo to take the whole swell away, track and clip, leaving the song as it was");
    command(&mut app, 'z', true);
    let redone = saved(&mut app);
    assert_eq!(redone.project.tracks, after.tracks, "wanted one redo to bring the swell track back as it landed");
    assert!(pooled(&redone, FIRST).pcm == wave.pcm, "wanted the redone swell to play the same wave");
}

#[test]
fn a_saved_song_keeps_the_swell_mark_and_its_wave_and_reopens_with_them() {
    let song = song(vec![held("lead")]);
    let mut app = open(&song, Some(LOOP));
    let (project, wave) = swell_of(&mut app, &song, Some(LOOP));
    let at = named(&project, FIRST);
    let first = saved(&mut app);
    let marked = first.document.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.get(at)).and_then(|track| track.get("swell")).and_then(Json::as_bool);
    assert_eq!(marked, Some(true), "wanted the saved song to mark tracks/{at} with \"swell\": true");
    let unmarked = first.document.get("tracks").and_then(Json::as_array).map(|tracks| tracks.iter().enumerate().filter(|(index, track)| *index != at && track.get("swell").is_some()).count());
    assert_eq!(unmarked, Some(0), "wanted no other track saved with a swell key");
    let mut reopened = open_text(&first.document.write());
    let again = saved(&mut reopened);
    assert!(again.project.tracks[at].swell, "wanted the reopened song's {FIRST} still a waiting swell");
    assert_eq!(again.project.tracks, project.tracks, "wanted the reopened song to hold the same tracks");
    assert!(pooled(&again, FIRST).pcm == wave.pcm, "wanted the reopened song to hold the swell's wave within it");
}

#[test]
fn the_mcp_swell_tool_lands_what_the_button_lands() {
    let song = song(vec![held("lead"), group("band"), soloed(member("kick"))]);
    let mut pressed = open(&song, Some(LOOP));
    let (by_button, button_wave) = swell_of(&mut pressed, &song, Some(LOOP));
    let mut asked = open(&song, Some(LOOP));
    let reply = call(&mut asked, "swell", "{}");
    assert!(!reply.failed, "wanted swell taken with a loop set, got {}", reply.text);
    grown(&mut asked, song.tracks.len());
    let by_tool = saved(&mut asked);
    assert_eq!(by_tool.project.tracks, by_button.tracks, "wanted the swell tool to land the same track, rack and clip as the SWELL button");
    assert!(pooled(&by_tool, FIRST).pcm == button_wave.pcm, "wanted the swell tool to render the same wave as the SWELL button");
}

#[test]
fn the_mcp_swell_tool_swells_the_beats_it_is_given_with_no_loop_set() {
    let song = song(vec![held("lead")]);
    let span = ((ASKED.0 * f64::from(TICKS_PER_BEAT)) as i32, (ASKED.1 * f64::from(TICKS_PER_BEAT)) as i32);
    let mut app = open(&song, None);
    let reply = call(&mut app, "swell", &format!(r#"{{"fromBeat":{},"untilBeat":{}}}"#, ASKED.0, ASKED.1));
    assert!(!reply.failed, "wanted swell taken with fromBeat and untilBeat, got {}", reply.text);
    grown(&mut app, song.tracks.len());
    let landed = saved(&mut app);
    let track = &landed.project.tracks[named(&landed.project, FIRST)];
    assert_eq!(track.clips.iter().map(|clip| (clip.start, clip.end())).collect::<Vec<(i32, i32)>>(), vec![span], "wanted one clip over beats {} to {}", ASKED.0, ASKED.1);
    assert!(track.swell && reverb_of(track) == Some((1.0, false, 0.0)), "wanted the tool's swell marked and holding one full-wet Reverb row at dry 0");
    assert!(pooled(&landed, FIRST).pcm == rendered(&song, span).pcm, "wanted the tool's swell to hold beats {} to {} rendered", ASKED.0, ASKED.1);
}

#[test]
fn the_mcp_swell_tool_is_refused_with_no_beats_given_and_no_loop_set() {
    let song = song(vec![held("lead")]);
    let mut app = open(&song, None);
    let reply = call(&mut app, "swell", "{}");
    assert!(reply.failed, "wanted swell refused with no loop, no selection and no beats, got {}", reply.text);
    let after = saved(&mut app);
    assert_eq!(after.project.tracks.len(), song.tracks.len(), "wanted no track added by a refused swell");
}

#[test]
fn hovering_swell_names_the_span_and_says_what_it_does() {
    let song = song(vec![held("lead")]);
    let mut app = open(&song, Some(LOOP));
    let cell = header_word(&mut app, SWELL).expect("wanted SWELL in the header with a loop set");
    let (x, y) = centre(cell);
    app.event(Event::Move { x, y });
    let fills = painted(&mut app);
    assert!(shown(&fills, SWELL, Tone::Ink50, READOUT_SCALE), "wanted the readout headed SWELL");
    assert!(shown(&fills, LOOP_SPELLED, Tone::Ink75, READOUT_SCALE), "wanted the readout to name the loop's length, {LOOP_SPELLED}");
    let missing = unsaid(&fills, SWELL_DESC);
    assert!(missing.is_empty(), "wanted the readout to say: {SWELL_DESC}; words missing {missing:?}");
}

#[test]
fn bounce_and_swell_hide_when_the_song_holds_64_tracks() {
    let mut roomy = open(&crowded(MOST_TRACKS - 1), Some(LOOP));
    assert!(header_word(&mut roomy, BOUNCE).is_some() && header_word(&mut roomy, SWELL).is_some(), "wanted BOUNCE and SWELL offered with a loop set and room for one more track");
    let mut full = open(&crowded(MOST_TRACKS), Some(LOOP));
    assert!(header_word(&mut full, BOUNCE).is_none(), "wanted BOUNCE hidden when the song already holds {MOST_TRACKS} tracks, as a bounce has nowhere to land");
    assert!(header_word(&mut full, SWELL).is_none(), "wanted SWELL hidden when the song already holds {MOST_TRACKS} tracks, as a swell has nowhere to land");
}

#[test]
fn the_mcp_swell_tool_is_refused_at_once_when_the_song_holds_64_tracks() {
    let mut app = open(&crowded(MOST_TRACKS), Some(LOOP));
    let looped = call(&mut app, "swell", "{}");
    assert!(looped.failed, "wanted swell refused at once with {MOST_TRACKS} tracks, as the button is not offered, got {}", looped.text);
    let asked = call(&mut app, "swell", &format!(r#"{{"fromBeat":{},"untilBeat":{}}}"#, ASKED.0, ASKED.1));
    assert!(asked.failed, "wanted swell over given beats refused at once with {MOST_TRACKS} tracks, got {}", asked.text);
}
