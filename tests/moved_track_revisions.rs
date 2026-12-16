use bp::app::App;
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{Project, Track};
use support::{call, fixed_ids};

const NAMES: [&str; 4] = ["A", "B", "C", "D"];
const GAINS: [f32; 4] = [0.2, 0.4, 0.6, 0.8];
const MOVED_ID: &str = "t000";
const MOVED_FROM: usize = 0;
const MOVED_TO: usize = 2;
const KEPT_GAIN: f32 = 0.3;
const REFUSED_GAIN: f32 = 0.9;

fn opened() -> App {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, (name, gain)) in NAMES.iter().zip(GAINS).enumerate() {
        project.add_track_outside(at, Track { name: String::from(*name), gain, ..Track::blank() });
    }
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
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

fn gain_of_moved(app: &mut App) -> Option<f32> {
    answered(app, "read", &format!(r#"{{"path":"tracks/{MOVED_ID}/gain"}}"#)).as_f64().map(|gain| gain as f32)
}

fn guarded_gain(app: &mut App, gain: f32, since: u64) -> Reply {
    call(app, "write", &format!(r#"{{"path":"tracks/{MOVED_ID}/gain","value":{gain},"unchangedSince":{since}}}"#))
}

#[test]
fn a_moved_track_reads_as_one_move_since_a_revision_and_a_guarded_write_naming_it_by_id_is_judged_against_that_track_alone() {
    let mut app = opened();
    let before_move = revision(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/{MOVED_FROM}","move":{MOVED_TO}}}"#));
    let since = answered(&mut app, "read", &format!(r#"{{"since":{before_move}}}"#));
    let changes: Vec<(String, String, String)> = since
        .get("changes")
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .map(|change| [change.get("path"), change.get("was"), change.get("now")].map(|part| part.map_or_else(String::new, |part| part.as_str().map_or_else(|| part.write(), String::from))))
        .map(|[path, was, now]| (path, was, now))
        .collect();
    let one_move = vec![(format!("tracks/{MOVED_TO}"), format!("tracks/{MOVED_FROM}"), String::from("moved"))];
    assert_eq!(changes, one_move, "wanted A moved from tracks/{MOVED_FROM} to tracks/{MOVED_TO} read since revision {before_move} as that one move, B and C shifting up unlisted, got {}", since.write());
    let kept = guarded_gain(&mut app, KEPT_GAIN, before_move);
    assert!(!kept.failed, "wanted a write to A's gain by its id, guarded by revision {before_move}, taken, A's own gain unchanged since though C, which sat at tracks/{MOVED_TO} then, held another, got {}", kept.text);
    assert_eq!(gain_of_moved(&mut app), Some(KEPT_GAIN), "wanted the guarded write to set A's gain");
    let before_return = revision(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/{MOVED_TO}","move":{MOVED_FROM}}}"#));
    let held_there = GAINS[1];
    written(&mut app, &format!(r#"{{"path":"tracks/{MOVED_ID}/gain","value":{held_there}}}"#));
    let refused = guarded_gain(&mut app, REFUSED_GAIN, before_return);
    assert!(refused.failed, "wanted a write to A's gain by its id, guarded by revision {before_return}, refused, A's own gain having changed since from {KEPT_GAIN} to {held_there}, the gain B held at A's new place then, got {}", refused.text);
    assert!(refused.text.contains(&format!("tracks/{MOVED_FROM}/gain")), "wanted the refusal to name A's gain at its path now, tracks/{MOVED_FROM}/gain, got {}", refused.text);
    assert_eq!(gain_of_moved(&mut app), Some(held_there), "wanted the refused write to leave A's gain as it was");
}
