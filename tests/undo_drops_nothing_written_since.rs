use bp::app::App;
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::Project;
use support::{call, fixed_ids};

const CLIP: &str = r#"{"startBeat":4,"lengthBeats":4,"notes":[[60,0,1]]}"#;
const LATER_CLIP: &str = r#"{"startBeat":4,"lengthBeats":4,"notes":[[64,0,1]]}"#;
const RACK: &str = r#"[{"kind":"midi"},{"kind":"core"},{"kind":"reverb"}]"#;
const CURVE: &str = r#"{"row":2,"param":"wet","nodes":[{"beat":4,"value":0.5},{"beat":8,"value":1}]}"#;
const LATER_NODE: &str = r#"{"beat":4,"value":0.8}"#;

fn opened() -> App {
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(Project::new()).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack","value":{RACK}}}"#));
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

fn starts(app: &mut App) -> Vec<f64> {
    let clips = answered(app, "read", r#"{"path":"tracks/0/clips"}"#);
    clips.as_array().unwrap_or(&[]).iter().filter_map(|clip| clip.get("startBeat").and_then(Json::as_f64)).collect()
}

fn text(json: &Json, key: &str) -> String {
    String::from(json.get(key).and_then(Json::as_str).unwrap_or_default())
}

fn undo(app: &mut App, revision: u64) -> Reply {
    call(app, "undo", &format!(r#"{{"revision":{revision}}}"#))
}

#[test]
fn an_undo_putting_a_moved_clip_back_on_the_start_of_a_clip_added_since_is_refused_naming_it_and_changes_nothing() {
    let mut app = opened();
    written(&mut app, &format!(r#"{{"path":"tracks/0/clips","value":[{CLIP}]}}"#));
    written(&mut app, r#"{"path":"tracks/0/clips/0/startBeat","value":0}"#);
    let moved = revision(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/0/clips/end","value":{LATER_CLIP}}}"#));
    assert_eq!(starts(&mut app), vec![0.0, 4.0], "wanted the clip moved to beat 0 and a later clip at beat 4, where it was");
    let clips = read(&mut app, "tracks/0/clips");
    let refused = undo(&mut app, moved);
    assert!(refused.failed, "wanted the undo of revision {moved} refused, as the clip going back to beat 4 would drop the clip written there since, a track keeping one clip a start, got {}", refused.text);
    assert!(refused.text.starts_with(&format!("Revision {moved} stays")), "wanted the refusal to say revision {moved} stays, got {}", refused.text);
    assert!(refused.text.contains("tracks/0/clips") && refused.text.contains("clip 1"), "wanted the refusal to name tracks/0/clips and clip 1, the clip it would drop, got {}", refused.text);
    assert_eq!(read(&mut app, "tracks/0/clips"), clips, "wanted the refused undo to leave both clips as they stood");
}

#[test]
fn an_undo_putting_a_moved_node_back_on_the_beat_of_a_node_added_since_is_refused_naming_it_and_changes_nothing() {
    let mut app = opened();
    written(&mut app, &format!(r#"{{"path":"tracks/0/curves","value":[{CURVE}]}}"#));
    written(&mut app, r#"{"path":"tracks/0/curves/0/nodes/0/beat","value":0}"#);
    let moved = revision(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/0/curves/0/nodes/end","value":{LATER_NODE}}}"#));
    let beats: Vec<f64> = answered(&mut app, "read", r#"{"path":"tracks/0/curves/0/nodes"}"#).as_array().unwrap_or(&[]).iter().filter_map(|node| node.get("beat").and_then(Json::as_f64)).collect();
    assert_eq!(beats, vec![0.0, 4.0, 8.0], "wanted the node moved to beat 0 and a later node at beat 4, where it was");
    let curves = read(&mut app, "tracks/0/curves");
    let refused = undo(&mut app, moved);
    assert!(refused.failed, "wanted the undo of revision {moved} refused, as the node going back to beat 4 would drop the node written there since, a curve keeping one node a beat, got {}", refused.text);
    assert!(refused.text.starts_with(&format!("Revision {moved} stays")), "wanted the refusal to say revision {moved} stays, got {}", refused.text);
    assert!(refused.text.contains("tracks/0/curves/0/nodes/1"), "wanted the refusal to name tracks/0/curves/0/nodes/1, the node it would drop, got {}", refused.text);
    assert_eq!(read(&mut app, "tracks/0/curves"), curves, "wanted the refused undo to leave every node as it stood");
}

#[test]
fn an_undo_removing_an_inserted_row_keeps_a_track_given_that_rows_id_since() {
    let mut app = opened();
    written(&mut app, r#"{"path":"tracks/0/rack/2","insert":{"kind":"delay"}}"#);
    let inserted = revision(&mut app);
    let row = answered(&mut app, "read", r#"{"path":"tracks/0/rack/2"}"#);
    let id = text(&row, "id");
    assert_eq!(text(&row, "kind"), "delay", "wanted the delay inserted at tracks/0/rack/2");
    written(&mut app, &format!(r#"{{"path":"tracks/end","insert":{{"kind":"midi","name":"Later","id":"{id}"}}}}"#));
    let tracks = answered(&mut app, "read", r#"{"path":"tracks"}"#);
    let later = tracks.as_array().and_then(|tracks| tracks.last()).cloned().unwrap_or(Json::Null);
    assert_eq!((text(&later, "name"), text(&later, "id")), (String::from("Later"), id.clone()), "wanted Later added last holding id {id}, the delay's, so the undo meets a track and a row sharing one id");
    let undone = undo(&mut app, inserted);
    assert!(!undone.failed, "wanted the undo of the delay's insert taken, got {}", undone.text);
    let kinds: Vec<String> = answered(&mut app, "read", r#"{"path":"tracks/0/rack"}"#).as_array().unwrap_or(&[]).iter().map(|row| text(row, "kind")).collect();
    assert_eq!(kinds, vec!["midi", "core", "reverb"], "wanted the undo to take the delay out of tracks/0's rack");
    let left = answered(&mut app, "read", r#"{"path":"tracks"}"#);
    let names: Vec<(String, String)> = left.as_array().unwrap_or(&[]).iter().map(|track| (text(track, "name"), text(track, "id"))).collect();
    assert!(names.contains(&(String::from("Later"), id.clone())), "wanted Later, written after the revision undone, kept with its id {id} though the delay the undo removed held that id, got {}", left.write());
}
