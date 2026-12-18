use bp::app::{App, Event, Opened, Request};
use bp::browser::Kind;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{READOUT_SCALE, VALUE_SCALE};
use bp::grid::BEAT_W;
use bp::json;
use bp::keyboard::Key;
use bp::project::{Aim, Clip, Curve, Node, Project, TICKS_PER_BEAT, TRACKS};
use std::collections::HashSet;
use support::{CHORD, CORE_ROW, HEIGHT, WIDTH, clip_block, painted, remembered};

const BEAT: i32 = TICKS_PER_BEAT;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const PITCH: i32 = TILE - BORDER;
const VOL_W: i32 = 28;
const COLUMN: i32 = PITCH + VOL_W + 2 * BORDER;
const LANE_H: i32 = TILE - 2 * BORDER;
const FAR: i32 = 600;
const END_GRAB: i32 = 8;
const UNDER_CLIP: i32 = 20;
const AUTO: &str = ",\"auto\":\"track\"";
const SONG_END: &str = "SONG END";
const TRACK: &str = "TRACK";
const NO_ROOM: &str = "NO ROOM";
const FILE: &str = "/x/Riffs/Imaginary.mid";
const STEM: &str = "Imaginary";
const OTHER_SONG: &str = "/x/Songs/Other.json";
const PPQ: u16 = 96;
const FINE_PPQ: u16 = 480;
const FORMAT_SINGLE: u16 = 0;
const FORMAT_PARALLEL: u16 = 1;
const NOTE_ON: u8 = 0x90;
const NOTE_OFF: u8 = 0x80;
const META: u8 = 0xFF;
const TRACK_NAME: u8 = 0x03;
const END_OF_TRACK: u8 = 0x2F;
const LOUD: u8 = 100;
const C4: u8 = 60;
const E4: u8 = 64;
const C2: u8 = 36;

fn quantity(value: u32) -> Vec<u8> {
    let mut out = vec![(value & 0x7F) as u8];
    let mut rest = value >> 7;
    while rest > 0 {
        out.push(0x80 | (rest & 0x7F) as u8);
        rest >>= 7;
    }
    out.reverse();
    out
}

fn chunk(tag: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = tag.to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn meta(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![META, kind];
    out.extend(quantity(data.len() as u32));
    out.extend_from_slice(data);
    out
}

fn midi_track(events: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
    let mut body = Vec::new();
    for (delta, event) in events {
        body.extend(quantity(delta));
        body.extend(event);
    }
    chunk(b"MTrk", &body)
}

fn midi_file(format: u16, division: u16, tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend_from_slice(&format.to_be_bytes());
    header.extend_from_slice(&(tracks.len() as u16).to_be_bytes());
    header.extend_from_slice(&division.to_be_bytes());
    let mut out = chunk(b"MThd", &header);
    for track in tracks {
        out.extend_from_slice(track);
    }
    out
}

fn one_bar_lead() -> Vec<u8> {
    let lead = midi_track(vec![(0, meta(TRACK_NAME, b"Lead")), (0, vec![NOTE_ON, C4, LOUD]), (96, vec![NOTE_OFF, C4, 0]), (0, meta(END_OF_TRACK, &[]))]);
    midi_file(FORMAT_SINGLE, PPQ, &[lead])
}

fn bass_and_keys() -> Vec<u8> {
    let bass = midi_track(vec![(0, meta(TRACK_NAME, b"Bass")), (0, vec![NOTE_ON, C2, LOUD]), (480, vec![NOTE_OFF, C2, 0]), (0, meta(END_OF_TRACK, &[]))]);
    let keys = midi_track(vec![(0, meta(TRACK_NAME, b"Keys")), (0, vec![NOTE_ON | 1, E4, LOUD]), (480, vec![NOTE_OFF | 1, E4, 0]), (0, meta(END_OF_TRACK, &[]))]);
    midi_file(FORMAT_PARALLEL, FINE_PPQ, &[bass, keys])
}

fn song(end: Option<i32>, tracks: usize) -> Project {
    let mut project = Project::new();
    while project.tracks.len() < tracks {
        project.add_midi_track(project.tracks.len());
    }
    project.firm_end = end.map(|beat| beat * BEAT);
    project
}

fn clipped(end: Option<i32>) -> Project {
    let mut project = song(end, 2);
    project.tracks[0].clips.push(Clip::chord(0, String::new(), &CHORD));
    project
}

fn open(project: &Project, extra: &str) -> App {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"snap\":\"1/4\"{extra}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn lane_x(beat: f64) -> i32 {
    COLUMN + (beat * BEAT_W).round() as i32
}

fn lane_middle(slot: usize) -> i32 {
    RAIL + slot as i32 * PITCH + BORDER + LANE_H / 2
}

fn click(app: &mut App, x: i32, y: i32) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
}

fn drag(app: &mut App, from: i32, to: i32, y: i32) {
    app.event(Event::Move { x: from, y });
    app.event(Event::Down { x: from, y, clicks: 1 });
    app.event(Event::Move { x: from + (to - from) / 2, y });
    app.event(Event::Move { x: to, y });
    app.event(Event::Up { x: to, y });
}

fn command(app: &mut App, key: char) {
    app.event(Event::Key { key: Key::Char(key), shift: false, command: true, repeat: false });
}

fn arrow(app: &mut App, shift: bool) {
    app.event(Event::Key { key: Key::Right, shift, command: false, repeat: false });
}

fn now(app: &mut App) -> Project {
    app.take_requests();
    app.not_remembered();
    app.event(Event::Blur);
    remembered(app)
}

fn spans(project: &Project, track: usize) -> Vec<(i32, i32)> {
    project.tracks[track].clips.iter().map(|clip| (clip.start / BEAT, clip.end() / BEAT)).collect()
}

fn spelled(text: &str, tone: Tone, scale: i32) -> Vec<Rect> {
    let mut list = DrawList::new();
    list.text(0, 0, text, tone, scale);
    list.fills().iter().map(|fill| fill.rect).collect()
}

fn written(fills: &[Fill], text: &str, tone: Tone, scale: i32) -> bool {
    let runs = spelled(text, tone, scale);
    let Some(&anchor) = runs.first() else {
        return false;
    };
    let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == tone).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
    inked.iter().filter(|&&(_, _, w, h)| (w, h) == (anchor.w, anchor.h)).any(|&(x, y, _, _)| runs.iter().all(|run| inked.contains(&(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h))))
}

fn noticed(app: &mut App, band: &str, name: &str) -> bool {
    let fills = painted(app);
    written(&fills, band, Tone::Ink50, READOUT_SCALE) && written(&fills, name, Tone::Ink75, READOUT_SCALE) && written(&fills, NO_ROOM, Tone::Ink100, VALUE_SCALE)
}

fn served(app: &mut App, bytes: &[u8]) -> Option<Project> {
    let mut remembered = None;
    loop {
        let requests = app.take_requests();
        if requests.is_empty() {
            break;
        }
        for request in requests {
            match request {
                Request::Read { path } => app.read(path, Some(bytes.to_vec())),
                Request::Remember { json } => remembered = Some(json),
                _ => {}
            }
        }
    }
    let session = json::parse(&remembered?).expect("wanted the remembered session to parse");
    Some(Project::from_json(session.get("project").expect("wanted the session to hold the project")).expect("wanted the remembered project to read"))
}

fn dropped(project: &Project, bytes: &[u8], x: i32, y: i32) -> (App, Option<Project>) {
    let mut app = open(project, "");
    app.dropped(String::from(FILE), Kind::Midi, x, y);
    let landed = served(&mut app, bytes);
    (app, landed)
}

#[test]
fn a_clip_dragged_toward_the_firm_end_stops_with_its_end_on_it() {
    let mut app = open(&clipped(Some(10)), "");
    drag(&mut app, lane_x(2.0), lane_x(2.0) + FAR, lane_middle(0));
    assert_eq!(spans(&now(&mut app), 0), [(6, 10)], "wanted the one-bar clip dragged far right to stop with its end on the firm end, beat 10");
}

#[test]
fn a_clips_end_resized_toward_the_firm_end_stops_on_it() {
    let mut app = open(&clipped(Some(10)), "");
    drag(&mut app, lane_x(4.0) - END_GRAB, lane_x(4.0) + FAR, lane_middle(0));
    assert_eq!(spans(&now(&mut app), 0), [(0, 10)], "wanted the clip's end dragged far right to stop on the firm end, beat 10");
}

#[test]
fn right_arrow_nudges_stop_with_the_clips_end_on_the_firm_end() {
    let mut app = open(&clipped(Some(6)), "");
    click(&mut app, lane_x(2.0), lane_middle(0));
    let mut starts = Vec::new();
    for _ in 0..3 {
        arrow(&mut app, false);
        starts.push(spans(&now(&mut app), 0)[0].0);
    }
    assert_eq!(starts, [1, 2, 2], "wanted quarter-note nudges of the one-bar clip to stop once its end meets the firm end on beat 6");
    let mut app = open(&clipped(Some(6)), "");
    click(&mut app, lane_x(2.0), lane_middle(0));
    arrow(&mut app, true);
    assert_eq!(spans(&now(&mut app), 0), [(2, 6)], "wanted a bar nudge cut short with the clip's end on the firm end, beat 6");
}

#[test]
fn a_clip_duplicate_without_room_before_the_firm_end_is_refused_with_its_notice() {
    let mut app = open(&clipped(Some(6)), "");
    click(&mut app, lane_x(2.0), lane_middle(0));
    command(&mut app, 'd');
    let shown = noticed(&mut app, SONG_END, "DUPLICATE");
    assert_eq!(spans(&now(&mut app), 0), [(0, 4)], "wanted no copy laid");
    assert!(shown, "wanted SONG END, DUPLICATE and NO ROOM shown for a duplicate of the picked MIDI clip that would pass the firm end");
    let mut app = open(&clipped(Some(8)), "");
    click(&mut app, lane_x(2.0), lane_middle(0));
    command(&mut app, 'd');
    assert_eq!(spans(&now(&mut app), 0), [(0, 4), (4, 8)], "wanted the duplicate laid when it ends right on the firm end");
}

#[test]
fn a_clip_paste_without_room_before_the_firm_end_is_refused_with_its_notice() {
    let mut app = open(&clipped(Some(6)), ",\"playheadBeat\":4");
    click(&mut app, lane_x(2.0), lane_middle(0));
    command(&mut app, 'c');
    command(&mut app, 'v');
    let shown = noticed(&mut app, SONG_END, "PASTE");
    let project = now(&mut app);
    assert_eq!((spans(&project, 0), spans(&project, 1)), (vec![(0, 4)], Vec::new()), "wanted nothing pasted");
    assert!(shown, "wanted SONG END, PASTE and NO ROOM shown for a paste of the picked MIDI clip at beat 4 that would end past the firm end on beat 6");
}

#[test]
fn insert_silence_without_room_before_the_firm_end_is_refused_with_its_notice() {
    let mut app = open(&clipped(Some(5)), ",\"loopStartBeat\":0,\"loopEndBeat\":2");
    command(&mut app, 'i');
    assert!(noticed(&mut app, SONG_END, "INSERT SILENCE"), "wanted SONG END, INSERT SILENCE and NO ROOM shown for two beats of silence that would push the clip's end to beat 6, past the firm end on beat 5");
    assert_eq!(spans(&now(&mut app), 0), [(0, 4)], "wanted the clip left where it was");
    let mut app = open(&clipped(Some(6)), ",\"loopStartBeat\":0,\"loopEndBeat\":2");
    command(&mut app, 'i');
    assert_eq!(spans(&now(&mut app), 0), [(2, 6)], "wanted the silence inserted when the clip's end lands right on the firm end");
}

#[test]
fn a_dropped_midi_file_that_would_pass_the_firm_end_lands_nothing_and_says_so() {
    let (mut app, landed) = dropped(&song(Some(10), 2), &one_bar_lead(), lane_x(8.5), lane_middle(1));
    assert!(landed.is_none_or(|project| project.tracks.iter().all(|track| track.clips.is_empty())), "wanted no clip landed from a one-bar file dropped on beat 8 before a firm end on beat 10");
    assert!(noticed(&mut app, SONG_END, STEM), "wanted SONG END, the file's name and NO ROOM shown");
    let (_, landed) = dropped(&song(Some(10), 2), &one_bar_lead(), lane_x(6.5), lane_middle(1));
    assert_eq!(landed.map(|project| spans(&project, 1)), Some(vec![(6, 10)]), "wanted the one-bar file dropped on beat 6 to land whole, ending on the firm end");
    let (mut app, landed) = dropped(&song(Some(10), 2), &bass_and_keys(), lane_x(8.5), lane_middle(1));
    let tracks = landed.as_ref().map_or(2, |project| project.tracks.len());
    assert!(tracks == 2 && landed.is_none_or(|project| project.tracks.iter().all(|track| track.clips.is_empty())), "wanted no part of a two-part file landed and no track added when its parts would pass the firm end, got {tracks} tracks");
    assert!(noticed(&mut app, SONG_END, STEM), "wanted SONG END, the file's name and NO ROOM shown for the two-part file");
}

#[test]
fn a_dropped_midi_file_lacking_track_room_lands_nothing_and_says_how_many_tracks_it_needs() {
    let (mut app, landed) = dropped(&song(None, TRACKS), &bass_and_keys(), lane_x(0.5), lane_middle(0));
    assert!(landed.is_none_or(|project| project.tracks.len() == TRACKS && project.tracks.iter().all(|track| track.clips.is_empty())), "wanted a two-part file dropped on a lane of a full song to land nothing");
    assert!(noticed(&mut app, TRACK, &format!("{STEM} \u{b7} NEEDS 1 MORE TRACK")), "wanted TRACK, the file's name with NEEDS 1 MORE TRACK, and NO ROOM shown");
    let (_, landed) = dropped(&song(None, TRACKS - 1), &bass_and_keys(), lane_x(0.5), lane_middle(0));
    let landed = landed.expect("wanted the drop with room remembered");
    assert_eq!((landed.tracks.len(), spans(&landed, 0).len()), (TRACKS, 1), "wanted the two-part file to land on the lane and on one new track when one track is free");
}

#[test]
fn a_track_duplicate_or_paste_without_room_for_every_track_adds_none_and_says_how_many_it_needs() {
    let full = song(None, TRACKS - 1);
    let mut app = open(&full, ",\"selected\":0,\"picked_tracks\":[1]");
    command(&mut app, 'd');
    assert!(noticed(&mut app, TRACK, "MIDI \u{b7} NEEDS 1 MORE TRACK"), "wanted TRACK, MIDI with NEEDS 1 MORE TRACK, and NO ROOM shown for two tracks duplicated with one free");
    assert_eq!(now(&mut app).tracks.len(), TRACKS - 1, "wanted no track added by the refused duplicate");
    command(&mut app, 'c');
    command(&mut app, 'v');
    assert!(noticed(&mut app, TRACK, "MIDI \u{b7} NEEDS 1 MORE TRACK"), "wanted the same notice for two tracks pasted with one free");
    assert_eq!(now(&mut app).tracks.len(), TRACKS - 1, "wanted no track added by the refused paste");
    let mut app = open(&song(None, TRACKS - 2), ",\"selected\":0,\"picked_tracks\":[1]");
    command(&mut app, 'd');
    assert_eq!(now(&mut app).tracks.len(), TRACKS, "wanted both tracks duplicated when two are free");
}

#[test]
fn a_track_pasted_from_a_longer_song_past_the_firm_end_is_refused_with_its_notice() {
    let mut longer = song(None, 2);
    longer.tracks[0].clips.push(Clip::chord(8 * BEAT, String::new(), &CHORD));
    let mut app = open(&longer, "");
    command(&mut app, 'c');
    let shorter = song(Some(8), 2);
    assert_eq!(app.opened(String::from(OTHER_SONG), Some(&shorter.to_json().write()), None), Opened::Project, "wanted the shorter song to open");
    app.take_requests();
    command(&mut app, 'v');
    assert!(noticed(&mut app, SONG_END, "PASTE"), "wanted SONG END, PASTE and NO ROOM shown for a track whose clip ends on beat 12 pasted into a song ending on beat 8");
    assert_eq!(now(&mut app).tracks.len(), 2, "wanted no track pasted");
}

fn swelling(end: Option<i32>) -> Project {
    let mut project = clipped(end);
    project.tracks.truncate(1);
    let nodes = vec![Node { tick: 0, travel: 0.0, bend: 0.0 }, Node { tick: BEAT, travel: 1.0, bend: 0.0 }];
    project.tracks[0].automation.curves.push(Curve { aim: Aim::knob(CORE_ROW, "OSC 1", "LEVEL"), lfo: None, steps: 0, nodes });
    project
}

fn node_ticks(project: &Project) -> Vec<i32> {
    project.tracks[0].automation.curves.iter().flat_map(|curve| &curve.nodes).map(|node| node.tick).collect()
}

#[test]
fn an_automation_node_drawn_and_dragged_toward_the_firm_end_is_held_on_it() {
    let block = clip_block(&painted(&mut open(&swelling(None), ",\"auto\":\"off\"")));
    let (x, y) = (block.x + (5.0 * BEAT_W) as i32, block.y + block.h + UNDER_CLIP);
    let mut open_ended = open(&swelling(None), AUTO);
    drag(&mut open_ended, x, x + FAR, y);
    let free = node_ticks(&now(&mut open_ended));
    assert!(free.len() == 3 && free[2] > 10 * BEAT, "wanted a node drawn after the last one and dragged far right to land far right in a song with no firm end, got ticks {free:?}");
    let mut app = open(&swelling(Some(8)), AUTO);
    drag(&mut app, x, x + FAR, y);
    assert_eq!(node_ticks(&now(&mut app)), [0, BEAT, 8 * BEAT], "wanted the node drawn on beat 5 and dragged far right held on the firm end, beat 8");
}
