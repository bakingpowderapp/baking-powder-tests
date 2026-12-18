use bp::app::App;
use bp::factory::PRESETS;
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{Project, RACK_ROWS, TRACKS, Track};
use std::path::Path;
use support::{call, fixed_ids};

const REMOVED: usize = 5;
const TIMES: usize = 4;
const SINGLES: usize = RACK_ROWS - 2 - TIMES;
const LAST_ROW: usize = 2 + SINGLES;
const GROWL: &str = "Instruments/Basses/Growl.json";
const EXTRA: &str = r#"{"path":"tracks/64","value":{"kind":"midi","name":"Extra"}}"#;

fn resumed(project: Project) -> App {
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn full() -> App {
    let mut project = Project::new();
    project.tracks.clear();
    for at in 0..TRACKS {
        project.add_track_outside(at, Track { name: format!("Part {at}"), ..Track::blank() });
    }
    resumed(project)
}

fn stocked() -> App {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("undo_into_a_full_song").join("Factory");
    let _ = std::fs::remove_dir_all(&root);
    let (path, text) = PRESETS.into_iter().find(|(path, _)| *path == GROWL).unwrap_or_else(|| panic!("wanted {GROWL} in the factory"));
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("wanted a preset's folder")).unwrap_or_else(|error| panic!("wanted {}: {error}", file.display()));
    std::fs::write(&file, text).unwrap_or_else(|error| panic!("wanted {} written: {error}", file.display()));
    let mut app = full();
    app.factory(root.to_str().map(String::from).expect("wanted the factory's path as text"));
    app.take_requests();
    app
}

fn answered(app: &mut App, tool: &str, args: &str) -> Json {
    let reply = call(app, tool, args);
    assert!(!reply.failed, "wanted {tool} {args} answered, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {tool} {args} to answer JSON, got {}", reply.text))
}

fn written(app: &mut App, args: &str) -> Reply {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
    reply
}

fn revision(app: &mut App) -> u64 {
    answered(app, "read", "{}").get("revision").and_then(Json::as_f64).expect("wanted the read to give its revision") as u64
}

fn read(app: &mut App, path: &str) -> String {
    answered(app, "read", &format!(r#"{{"path":"{path}"}}"#)).write()
}

fn ids(app: &mut App) -> Vec<String> {
    let tracks = answered(app, "read", r#"{"path":"tracks"}"#);
    tracks.as_array().unwrap_or(&[]).iter().map(|track| String::from(track.get("id").and_then(Json::as_str).unwrap_or_default())).collect()
}

fn undo(app: &mut App, revision: u64) -> Reply {
    call(app, "undo", &format!(r#"{{"revision":{revision}}}"#))
}

fn refused_whole(mut app: App, args: &str, wanted: &str) {
    let before = read(&mut app, "tracks");
    let reply = call(&mut app, "write", args);
    assert!(reply.failed, "wanted {args} refused on a song of {TRACKS} tracks, got {}", reply.text);
    assert!(reply.text.contains(wanted), "wanted {args} refused with {wanted:?}, got {}", reply.text);
    assert_eq!(read(&mut app, "tracks"), before, "wanted the refused {args} to leave every track as it stood");
}

#[test]
fn an_undo_that_would_bring_a_removed_track_back_into_a_full_song_is_refused_naming_it_and_changes_nothing() {
    let mut app = full();
    let whole = ids(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/{REMOVED}","value":null}}"#));
    let removal = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/end","insert":{"kind":"midi","name":"Later"}}"#);
    let filled = read(&mut app, "tracks");
    assert_eq!(ids(&mut app).len(), TRACKS, "wanted Later to fill the song again");
    let refused = undo(&mut app, removal);
    assert!(refused.failed, "wanted the undo of revision {removal} refused, as Part {REMOVED} returning would make {} tracks, got {}", TRACKS + 1, refused.text);
    let named = format!("Revision {removal} stays: tracks/t{REMOVED:03} Part {REMOVED} would return, making {} tracks, and a song holds {TRACKS} at most", TRACKS + 1);
    assert!(refused.text.starts_with(&named), "wanted the refusal to name Part {REMOVED} by its id and the limit, {named:?}, got {}", refused.text);
    assert_eq!(read(&mut app, "tracks"), filled, "wanted the refused undo to leave every track as it stood, Later last");
    written(&mut app, &format!(r#"{{"path":"tracks/{}","value":null}}"#, TRACKS - 1));
    let undone = undo(&mut app, removal);
    assert!(!undone.failed, "wanted the undo taken once Later's removal made room, got {}", undone.text);
    assert_eq!(ids(&mut app), whole, "wanted Part {REMOVED} back at tracks/{REMOVED}, every other track where it stood");
}

#[test]
fn an_undo_that_would_crowd_a_rack_strand_a_member_or_put_a_second_curve_or_lfo_on_a_lane_is_refused_naming_it_and_changes_nothing() {
    let mut app = resumed(Project::new());
    let singles = vec![r#"{"kind":"delay"}"#; SINGLES].join(",");
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack","value":[{{"kind":"midi"}},{{"kind":"core"}},{{"kind":"delay","times":{TIMES}}},{singles}]}}"#));
    written(&mut app, r#"{"path":"tracks/0/rack/2/times","value":1}"#);
    let thinned = revision(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{LAST_ROW}/times","value":{TIMES}}}"#));
    let rack = read(&mut app, "tracks/0/rack");
    let crowded = undo(&mut app, thinned);
    assert!(crowded.failed, "wanted the undo of revision {thinned} refused, as times {TIMES} back on tracks/0/rack/2 beside times {TIMES} on tracks/0/rack/{LAST_ROW} would count {} rows, got {}", RACK_ROWS + TIMES - 1, crowded.text);
    let named = format!("Revision {thinned} stays: tracks/0/rack would be {} rows more than the {RACK_ROWS} a rack holds", TIMES - 1);
    assert!(crowded.text.starts_with(&named), "wanted the refusal to name the rack and how far over, {named:?}, got {}", crowded.text);
    assert_eq!(read(&mut app, "tracks/0/rack"), rack, "wanted the refused undo to leave the rack as it stood, times {TIMES} kept on tracks/0/rack/{LAST_ROW}");

    let mut project = Project::new();
    project.tracks.clear();
    project.tracks.push(Track { name: String::from("Group"), group: true, ..Track::blank() });
    project.tracks.push(Track { name: String::from("Member"), inside: true, ..Track::blank() });
    project.tracks.push(Track { name: String::from("Other"), ..Track::blank() });
    let mut app = resumed(project);
    written(&mut app, r#"{"path":"tracks/1/inGroup","value":false}"#);
    let left = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0","value":null}"#);
    let tracks = read(&mut app, "tracks");
    let stranded = undo(&mut app, left);
    assert!(stranded.failed, "wanted the undo of revision {left} refused, as Member back inGroup would sit at tracks/0 with its group removed since, got {}", stranded.text);
    let named = format!("Revision {left} stays: tracks/0 would be marked inGroup with no group or member right above it");
    assert!(stranded.text.starts_with(&named), "wanted the refusal to name Member's path, {named:?}, got {}", stranded.text);
    assert_eq!(read(&mut app, "tracks"), tracks, "wanted the refused undo to leave Member out of any group");

    for (list, first, moved, second, lane) in [
        ("curves", r#"{"send":0,"nodes":[{"beat":0,"value":0.5},{"beat":4,"value":1}]}"#, r#"{"send":1,"nodes":[{"beat":0,"value":0.5},{"beat":4,"value":1}]}"#, r#"{"send":0,"nodes":[{"beat":0,"value":0.25},{"beat":8,"value":0.75}]}"#, "a second curve on send 0"),
        ("lfos", r#"{"param":"gain","amount":0.5}"#, r#"{"send":1,"amount":0.5}"#, r#"{"param":"gain","amount":0.3}"#, "a second LFO on gain"),
    ] {
        let mut app = resumed(Project::new());
        written(&mut app, &format!(r#"{{"path":"tracks/0/{list}","value":[{first}]}}"#));
        written(&mut app, &format!(r#"{{"path":"tracks/0/{list}/0","value":{moved}}}"#));
        let aside = revision(&mut app);
        written(&mut app, &format!(r#"{{"path":"tracks/0/{list}/1","value":{second}}}"#));
        let lanes = read(&mut app, &format!("tracks/0/{list}"));
        let doubled = undo(&mut app, aside);
        assert!(doubled.failed, "wanted the undo of revision {aside} refused, as the first of tracks/0/{list} going back to its lane would drop the later one written there since, got {}", doubled.text);
        let named = format!("Revision {aside} stays: tracks/0/{list}/1 would be dropped as {lane}");
        assert!(doubled.text.starts_with(&named), "wanted the refusal to name the later one and its lane, {named:?}, got {}", doubled.text);
        assert_eq!(read(&mut app, &format!("tracks/0/{list}")), lanes, "wanted the refused undo to leave tracks/0/{list} as it stood, both kept");
    }
}

#[test]
fn a_write_carrying_a_full_song_past_its_tracks_at_any_edit_is_refused_whole_before_a_later_operation_could_drop_one() {
    let past = format!("Nothing written: tracks would hold {}, and a song holds {TRACKS} at most", TRACKS + 1);
    let later = [r#"{"fromBeat":0,"insert":4}"#, r#"{"path":"tracks/0","value":null}"#, r#"{"path":"tracks/0","move":3}"#, r#"{"path":"tracks/0","duplicate":true}"#, r#"{"fromBeat":0,"copy":4,"toBeat":8}"#, r#"{"fromBeat":0,"remove":4}"#, r#"{"path":"tracks/64","value":null}"#];
    for edit in later {
        refused_whole(full(), &format!(r#"{{"edits":[{EXTRA},{edit}]}}"#), &past);
    }
    refused_whole(full(), &format!(r#"{{"edits":[{EXTRA},{}],"preview":true}}"#, later[0]), &past);
    refused_whole(full(), &format!(r#"{{"edits":[{EXTRA}]}}"#), &past);
    refused_whole(stocked(), &format!(r#"{{"edits":[{{"path":"tracks/64","value":{{"kind":"midi","name":"Extra","preset":"{GROWL}"}}}},{}]}}"#, later[0]), &past);
    refused_whole(full(), &format!(r#"{{"edits":[{{"path":"returns/16","value":{{}}}},{}]}}"#, later[0]), "returns holds a set 16 items, returns/0 to returns/15; none at 16");
    refused_whole(full(), r#"{"path":"tracks/end","insert":{"kind":"midi","name":"Extra"}}"#, &format!("The project holds {TRACKS} tracks, its most"));
    refused_whole(full(), r#"{"path":"tracks/3","duplicate":true}"#, &format!("The project holds {TRACKS} tracks; 1 more would pass {TRACKS}"));
    refused_whole(full(), r#"{"edits":[{"path":"tracks/0","value":null},{"path":"tracks/end","insert":{"kind":"midi","name":"Extra"}},{"path":"tracks/end","insert":{"kind":"midi","name":"Again"}}]}"#, &format!("The project holds {TRACKS} tracks, its most"));
    let mut app = full();
    let tracks = answered(&mut app, "read", r#"{"path":"tracks"}"#);
    let mut list = tracks.as_array().unwrap_or(&[]).to_vec();
    list.push(json::parse(r#"{"kind":"midi","name":"Extra"}"#).expect("wanted the extra track to parse"));
    let listed = Json::Array(list);
    refused_whole(full(), &format!(r#"{{"path":"tracks","value":{}}}"#, listed.write()), &past);
    let mut song = answered(&mut app, "read", "{}");
    if let Json::Object(fields) = &mut song {
        fields.retain(|(key, _)| key != "revision");
        fields.iter_mut().filter(|(key, _)| key == "tracks").for_each(|(_, value)| *value = listed.clone());
    }
    refused_whole(app, &format!(r#"{{"path":"","value":{}}}"#, song.write()), &past);
}
