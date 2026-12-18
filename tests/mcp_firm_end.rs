use bp::app::{App, Request};
use bp::json::{self, Json};
use bp::mcp::{Call, Pulse, Reply};
use bp::project::{Project, TICKS_PER_BEAT};
use std::path::Path;
use std::time::Duration;
use support::{beat_frame, call};

const END: i32 = 16;
const PATIENCE: Duration = Duration::from_secs(120);
const TICK: f32 = 0.01;
const PAUSE: Duration = Duration::from_millis(2);
const HEADER: usize = 68;
const NO_ROOM: &str = "past the song end, firmEndBeat 16: no room; write firmEndBeat later first, or 0 for no song end";
const HELD_UNTIL: &str = "untilBeat 24 pulled back to the song end, firmEndBeat 16";

fn open(end: Option<i32>) -> App {
    let mut project = Project::new();
    project.firm_end = end.map(|beat| beat * TICKS_PER_BEAT);
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.take_requests();
    app
}

fn clip(track: usize, start: i32, length: i32) -> String {
    format!(r#"{{"path":"tracks/{track}/clips/0","value":{{"startBeat":{start},"lengthBeats":{length},"name":"held","notes":[{{"pitch":60,"startBeat":0,"lengthBeats":{length}}}]}}}}"#)
}

fn edits(edits: &[String]) -> String {
    format!(r#"{{"edits":[{}]}}"#, edits.join(","))
}

fn root(key: &str, value: f64) -> String {
    format!(r#"{{"path":"{key}","value":{value}}}"#)
}

fn written(app: &mut App, args: &str) -> String {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted {args} written, got {}", reply.text);
    reply.text
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn beat_at(app: &mut App, path: &str) -> Option<f64> {
    let found = read(app, path);
    found.as_f64().or_else(|| found.get("default").and_then(Json::as_f64))
}

fn clips_on(app: &mut App, track: usize) -> usize {
    read(app, &format!("tracks/{track}")).get("clips").and_then(Json::as_array).map_or(0, <[Json]>::len)
}

fn answered(app: &mut App, tool: &str, args: &str) -> Reply {
    let (asked, waiting) = Call::new(tool, json::parse(args).expect("wanted the arguments to parse"));
    app.deliver(asked);
    let answer = std::thread::spawn(move || waiting.reply(PATIENCE, &Pulse::default()));
    while !answer.is_finished() {
        app.tick(TICK);
        std::thread::sleep(PAUSE);
    }
    answer.join().expect("wanted the call answered")
}

fn sounding() -> App {
    let mut app = open(Some(END));
    written(&mut app, &clip(0, 0, END));
    app
}

#[test]
fn firm_end_beat_is_written_and_read_back_and_zero_takes_it_away() {
    let mut app = open(None);
    written(&mut app, &root("firmEndBeat", 16.0));
    assert_eq!(beat_at(&mut app, "firmEndBeat"), Some(16.0), "wanted firmEndBeat 16 read back");
    assert_eq!(beat_at(&mut app, "endBeat"), Some(16.0), "wanted endBeat to name the firm end");
    written(&mut app, &root("firmEndBeat", 0.0));
    assert_eq!(beat_at(&mut app, "firmEndBeat"), Some(0.0), "wanted firmEndBeat 0 read back as no song end");
    written(&mut app, &clip(0, 4, 2));
    written(&mut app, &clip(1, 20, 4));
    assert_eq!(clips_on(&mut app, 1), 1, "wanted a clip on beat 20 to land with no song end");
}

#[test]
fn material_past_the_end_refuses_the_whole_write_naming_it_with_no_room() {
    let mut app = open(Some(END));
    let reply = call(&mut app, "write", &edits(&[clip(0, 0, 4), clip(1, 12, 8)]));
    assert!(reply.failed, "wanted a write putting a clip past the firm end refused, got {}", reply.text);
    assert_eq!(reply.text, format!("Nothing written: tracks/1/clips/0 would end at beat 20, {NO_ROOM}"), "wanted the refusal to name the clip, where it would end and the room");
    assert_eq!((clips_on(&mut app, 0), clips_on(&mut app, 1)), (0, 0), "wanted nothing written, the clip that fit included");
    let reply = call(&mut app, "write", &edits(&[clip(1, 12, 8), root("firmEndBeat", 32.0)]));
    assert!(reply.failed && reply.text.contains("would end at beat 20"), "wanted a clip past the end refused though a later edit of the same write moves the end, got {}", reply.text);
    written(&mut app, &edits(&[root("firmEndBeat", 32.0), clip(1, 12, 8)]));
    assert_eq!(clips_on(&mut app, 1), 1, "wanted the clip landed once an earlier edit of the write moved the end to beat 32");
}

#[test]
fn a_firm_end_written_left_of_the_material_is_raised_to_it_and_the_reply_says_so() {
    let mut app = open(None);
    written(&mut app, &clip(0, 0, 8));
    let reply = written(&mut app, &root("firmEndBeat", 4.0));
    assert!(reply.contains("firmEndBeat 4 raised to 8, where the last clip or automation node ends, as the song end never cuts material"), "wanted the reply to say the end was raised to the clip's end, got {reply}");
    assert_eq!(beat_at(&mut app, "firmEndBeat"), Some(8.0), "wanted firmEndBeat read back as 8");
}

#[test]
fn the_loop_and_start_mark_are_held_before_the_end_and_the_reply_says_so() {
    let mut app = open(Some(END));
    let reply = written(&mut app, &edits(&[root("loopStartBeat", 8.0), root("loopEndBeat", 24.0)]));
    assert!(reply.contains("loopEndBeat 24 pulled back to the song end, firmEndBeat 16"), "wanted the loop's end said pulled back to the firm end, got {reply}");
    assert_eq!((beat_at(&mut app, "loopStartBeat"), beat_at(&mut app, "loopEndBeat")), (Some(8.0), Some(16.0)), "wanted the loop kept from beat 8 to the end");
    let reply = written(&mut app, &root("playheadBeat", 20.0));
    assert!(reply.contains("playheadBeat 20 pulled back to 15, the last grid line before the song end, firmEndBeat 16"), "wanted the start mark said pulled back to the last grid line before the end, got {reply}");
    assert_eq!(beat_at(&mut app, "playheadBeat"), Some(15.0), "wanted the start mark read back on beat 15");
    let reply = written(&mut app, &edits(&[root("loopStartBeat", 16.0), root("loopEndBeat", 20.0)]));
    assert!(reply.contains("no loop kept, as it starts at or past the song end, firmEndBeat 16"), "wanted a loop starting on the end said dropped, got {reply}");
}

#[test]
fn play_is_held_to_the_end_and_says_so() {
    let mut app = open(Some(END));
    let reply = call(&mut app, "play", r#"{"beat":20}"#);
    assert_eq!((reply.failed, reply.text.as_str()), (false, "Playing from beat 15; beat 20 pulled back to 15, the last grid line before the song end, firmEndBeat 16"), "wanted play from past the end pulled back and said");
    let reply = call(&mut app, "play", r#"{"beat":4,"untilBeat":24}"#);
    assert_eq!((reply.failed, reply.text.as_str()), (false, "Playing from beat 4, looping beats 4 to 16; untilBeat 24 pulled back to the song end, firmEndBeat 16"), "wanted a loop past the end held to it and said");
    let reply = call(&mut app, "play", r#"{"beat":20,"untilBeat":24}"#);
    assert_eq!((reply.failed, reply.text.as_str()), (true, "beat 20 lies at or past the song end, firmEndBeat 16, so no loop fits there; play from before it"), "wanted a loop starting past the end refused");
}

#[test]
fn listen_and_headroom_spans_are_held_to_the_end_and_a_start_at_or_past_it_is_refused() {
    let mut app = sounding();
    let heard = answered(&mut app, "listen", r#"{"fromBeat":0,"untilBeat":24}"#);
    assert!(!heard.failed, "wanted listen answered, got {}", heard.text);
    let flags: Vec<String> = json::parse(&heard.text).and_then(|heard| heard.get("flags").and_then(Json::as_array).map(|flags| flags.iter().filter_map(Json::as_str).map(String::from).collect())).unwrap_or_default();
    assert!(flags.iter().any(|flag| flag.starts_with(HELD_UNTIL)), "wanted listen's flags to say untilBeat was pulled back, got {flags:?}");
    for tool in ["listen", "headroom"] {
        let past = answered(&mut app, tool, r#"{"fromBeat":20,"untilBeat":24}"#);
        assert!(past.failed && past.text == "fromBeat 20 is past the song end, firmEndBeat 16", "wanted {tool} from past the end refused, got {}", past.text);
        let at = answered(&mut app, tool, r#"{"fromBeat":16,"untilBeat":24}"#);
        assert!(at.failed && at.text == "fromBeat 16 is at the song end, firmEndBeat 16", "wanted {tool} from the end refused, got {}", at.text);
    }
    let headroom = answered(&mut app, "headroom", r#"{"fromBeat":0,"untilBeat":24}"#);
    assert!(!headroom.failed && headroom.text.contains(HELD_UNTIL), "wanted headroom's reply to say untilBeat was pulled back, got {}", headroom.text);
}

#[test]
fn an_export_span_is_held_to_the_end_cut_there_and_said() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mcp_firm_end");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("wanted {}: {error}", folder.display()));
    let folder = folder.to_string_lossy().into_owned();
    let mut app = sounding();
    app.folder_picked(Some(folder.clone()));
    app.take_requests();
    let refused = call(&mut app, "export", &format!(r#"{{"path":"{folder}/late.wav","fromBeat":20,"untilBeat":24}}"#));
    assert!(refused.failed && refused.text == "fromBeat 20 is past the song end, firmEndBeat 16", "wanted an export from past the end refused, got {}", refused.text);
    let path = format!("{folder}/held.wav");
    let reply = call(&mut app, "export", &format!(r#"{{"path":"{path}","fromBeat":0,"untilBeat":24}}"#));
    assert!(!reply.failed && reply.text.starts_with(&format!("Rendered beats 0 to 16 once, cut at beat 16, {HELD_UNTIL}")), "wanted the export held to the firm end, cut there, and said, got {}", reply.text);
    let mut frames = None;
    for _ in 0..(PATIENCE.as_secs() * 100) {
        app.tick(TICK);
        if let Some(bytes) = app.take_requests().into_iter().find_map(|request| if let Request::Exported { bytes, .. } = request { Some(bytes) } else { None }) {
            frames = Some((bytes.len() - HEADER) / 6);
            break;
        }
        std::thread::sleep(PAUSE);
    }
    assert_eq!(frames, Some(beat_frame(END as usize)), "wanted the exported file exactly the sixteen beats to the end long");
    let _ = std::fs::remove_dir_all(&folder);
}
