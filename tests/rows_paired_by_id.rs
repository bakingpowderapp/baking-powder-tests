use bp::app::App;
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::Project;
use support::{call, fixed_ids};

const RACK: &str = r#"[{"kind":"midi"},{"kind":"core"},{"kind":"delay","wet":0.3},{"kind":"reverb","wet":0.4},{"kind":"delay","wet":0.5}]"#;
const TWINS: &str = r#"[{"kind":"midi"},{"kind":"core"},{"kind":"delay","wet":0.3},{"kind":"delay","wet":0.3}]"#;
const RETURN: &str = r#"[{"kind":"delay","wet":0.3},{"kind":"reverb","wet":0.4},{"kind":"delay","wet":0.5}]"#;
const CURVE: &str = r#"{"param":"wet","nodes":[{"beat":0,"value":0.5},{"beat":4,"value":1}]}"#;

type Seen = (String, String, String);

fn opened(rack: &str) -> App {
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(Project::new()).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack","value":{rack}}}"#));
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

fn read(app: &mut App, path: &str) -> Json {
    answered(app, "read", &format!(r#"{{"path":"{path}"}}"#))
}

fn rows(app: &mut App, host: &str) -> Vec<(String, String, f64)> {
    let rack = read(app, &format!("{host}/rack"));
    let text = |row: &Json, key: &str| String::from(row.get(key).and_then(Json::as_str).unwrap_or_default());
    rack.as_array().unwrap_or(&[]).iter().map(|row| (text(row, "id"), text(row, "kind"), row.get("wet").and_then(Json::as_f64).unwrap_or(-1.0))).collect()
}

fn ids(app: &mut App, host: &str) -> Vec<String> {
    rows(app, host).into_iter().map(|(id, _, _)| id).collect()
}

fn aimed(app: &mut App, list: &str) -> Vec<f64> {
    read(app, &format!("tracks/0/{list}")).as_array().unwrap_or(&[]).iter().filter_map(|lane| lane.get("row").and_then(Json::as_f64)).collect()
}

fn since(app: &mut App, revision: u64, path: &str) -> Vec<Seen> {
    let read = answered(app, "read", &format!(r#"{{"since":{revision},"path":"{path}"}}"#));
    let text = |part: Option<&Json>| part.map_or_else(String::new, |part| part.as_str().map_or_else(|| part.write(), String::from));
    read.get("changes").and_then(Json::as_array).unwrap_or(&[]).iter().map(|change| (text(change.get("path")), text(change.get("was")), text(change.get("now")))).collect()
}

fn seen(path: &str, was: &str, now: &str) -> Seen {
    (String::from(path), String::from(was), String::from(now))
}

fn undo(app: &mut App, revision: u64) -> Reply {
    call(app, "undo", &format!(r#"{{"revision":{revision}}}"#))
}

#[test]
fn a_moved_row_reads_since_and_in_a_preview_as_one_move_and_a_removed_row_by_its_id() {
    let mut app = opened(RACK);
    written(&mut app, &format!(r#"{{"path":"tracks/0/curves","value":[{}]}}"#, CURVE.replacen('{', r#"{"row":4,"#, 1)));
    let at_first = revision(&mut app);
    let preview = written(&mut app, r#"{"path":"tracks/0/rack/2","move":4,"preview":true}"#);
    let listed: Vec<&str> = preview.text.lines().filter(|line| line.starts_with("tracks/")).collect();
    assert_eq!(listed, vec!["tracks/0/rack/4: was tracks/0/rack/2, now moved"], "wanted the preview of a delay moved from rack/2 to rack/4 to list that one move, the reverb and delay it shifts and the curve renumbered on the last delay unnamed, got {}", preview.text);
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":4}"#);
    assert_eq!(since(&mut app, at_first, ""), vec![seen("tracks/0/rack/4", "tracks/0/rack/2", "moved")], "wanted the move read since the revision before it as one change");
    assert_eq!(since(&mut app, at_first, "tracks/0/rack/2/wet"), vec![seen("tracks/0/rack/2", "tracks/0/rack/3", "moved")], "wanted a read since under the reverb, shifted from rack/3 to rack/2, to show where it sat then");
    let at_moved = revision(&mut app);
    let reverb = ids(&mut app, "tracks/0")[2].clone();
    written(&mut app, r#"{"path":"tracks/0/rack/2","value":null}"#);
    written(&mut app, r#"{"path":"tracks/0/rack/end","insert":{"kind":"eq"}}"#);
    let changes = since(&mut app, at_moved, "");
    let told: Vec<Seen> = changes.iter().map(|(path, was, now)| (path.clone(), was.clone(), if now.contains("\"eq\"") { String::from("an eq") } else { now.clone() })).collect();
    let wanted = vec![seen("tracks/0/rack/4", "nothing", "an eq"), seen(&format!("tracks/0/rack/{reverb}"), "tracks/0/rack/2", "removed")];
    assert_eq!(told, wanted, "wanted the reverb removed read at its id and the eq added at its path, the delays it shifted and the curve on the last one unnamed, got {changes:?}");
}

#[test]
fn a_guarded_write_to_a_row_is_judged_against_the_row_that_held_its_index_at_the_revision() {
    let mut app = opened(TWINS);
    let at = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":3}"#);
    let before = rows(&mut app, "tracks/0");
    for (row, then) in [(2, 3), (3, 2)] {
        let refused = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/{row}/wet","value":0.9,"unchangedSince":{at}}}"#));
        assert!(refused.failed, "wanted the guarded write at tracks/0/rack/{row} refused, the twin delay there having sat at rack/{then} at revision {at}, got {}", refused.text);
        let named = format!("tracks/0/rack/{row} (the row at tracks/0/rack/{then} then)");
        assert!(refused.text.contains(&named), "wanted the refusal to name {named}, got {}", refused.text);
    }
    assert_eq!(rows(&mut app, "tracks/0"), before, "wanted the refused writes to leave both delays as they stood");
    let core = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/1/level","value":0.7,"unchangedSince":{at}}}"#));
    assert!(!core.failed && core.text.contains("1 change elsewhere"), "wanted a guarded write to the Core, which held rack/1 then too, taken, the swap counted as one change elsewhere, got {}", core.text);
    let at_core = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/1","insert":{"kind":"eq"}}"#);
    let added = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/1/outputDb","value":-3,"unchangedSince":{at_core}}}"#));
    assert!(added.failed && added.text.contains("tracks/0/rack/1") && !added.text.contains("tracks/0/rack/1 (the row"), "wanted a guarded write to the eq inserted since refused naming tracks/0/rack/1, got {}", added.text);
    let shifted = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/rack/2/level","value":0.5,"unchangedSince":{at_core}}}"#));
    assert!(shifted.failed && shifted.text.contains("tracks/0/rack/2 (the row at tracks/0/rack/1 then)"), "wanted a guarded write at rack/2, where the Core now sits, refused as the Core held rack/1 then, got {}", shifted.text);
}

#[test]
fn an_undo_puts_a_write_back_on_its_own_rows_and_lanes_wherever_they_moved_since() {
    let mut app = opened(RACK);
    written(&mut app, r#"{"path":"tracks/0/rack/2/wet","value":0.8}"#);
    let set = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":4}"#);
    let undone = undo(&mut app, set);
    assert!(!undone.failed, "wanted the wet written on the first delay undone though the delay moved to rack/4 since, got {}", undone.text);
    let wets: Vec<f64> = rows(&mut app, "tracks/0").into_iter().map(|(_, _, wet)| wet).collect();
    assert_eq!(wets, vec![-1.0, -1.0, 0.4, 0.5, 0.3], "wanted wet 0.3 back on the first delay at rack/4, the reverb and other delay untouched");

    let mut app = opened(RACK);
    for list in ["curves", "lfos"] {
        let lane = if list == "curves" { CURVE.replacen('{', r#"{"row":3,"#, 1) } else { String::from(r#"{"row":3,"param":"decayS","amount":0.5}"#) };
        written(&mut app, &format!(r#"{{"path":"tracks/0/{list}","value":[{lane}]}}"#));
    }
    written(&mut app, r#"{"edits":[{"path":"tracks/0/curves/0","value":null},{"path":"tracks/0/lfos/0","value":null}]}"#);
    let cleared = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/3","move":2}"#);
    let undone = undo(&mut app, cleared);
    assert!(!undone.failed, "wanted the curve and LFO cleared off the reverb brought back though the reverb moved to rack/2 since, got {}", undone.text);
    assert_eq!((aimed(&mut app, "curves"), aimed(&mut app, "lfos")), (vec![2.0], vec![2.0]), "wanted the curve and LFO back on the reverb, now at rack/2, not on the delay that took rack/3");

    let mut app = opened(RACK);
    let whole = ids(&mut app, "tracks/0");
    written(&mut app, r#"{"path":"tracks/0/rack/3","value":null}"#);
    let removed = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","insert":{"kind":"eq"}}"#);
    let eq = ids(&mut app, "tracks/0")[2].clone();
    let undone = undo(&mut app, removed);
    assert!(!undone.failed, "wanted the reverb's removal undone though an eq went in above it since, got {}", undone.text);
    let wanted: Vec<String> = [&whole[..2], &[eq.clone()], &whole[2..]].concat();
    assert_eq!(ids(&mut app, "tracks/0"), wanted, "wanted the reverb back after the delay it sat below, the eq kept where it went in");

    let mut app = opened(RACK);
    let whole = ids(&mut app, "tracks/0");
    written(&mut app, r#"{"path":"tracks/0/rack/4","move":2}"#);
    let moved = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","insert":{"kind":"eq"}}"#);
    let eq = ids(&mut app, "tracks/0")[2].clone();
    let undone = undo(&mut app, moved);
    assert!(!undone.failed, "wanted the move of the last delay undone though an eq went in above it since, got {}", undone.text);
    let wanted: Vec<String> = [&whole[..2], &[eq], &whole[2..]].concat();
    assert_eq!(ids(&mut app, "tracks/0"), wanted, "wanted the last delay back after the reverb it sat below");

    let mut app = opened(RACK);
    let whole = ids(&mut app, "tracks/0");
    written(&mut app, r#"{"path":"tracks/0/rack/3","insert":{"kind":"eq"}}"#);
    let inserted = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":5}"#);
    let undone = undo(&mut app, inserted);
    assert!(!undone.failed, "wanted the eq's insert undone though the first delay moved below it since, got {}", undone.text);
    let wanted: Vec<String> = [&whole[..2], &whole[3..], &whole[2..3]].concat();
    assert_eq!(ids(&mut app, "tracks/0"), wanted, "wanted the eq gone and the first delay left last, where it was moved since");
}

#[test]
fn an_undo_follows_a_returns_rows_by_id_and_refuses_naming_a_row_removed_since() {
    let mut app = opened(RACK);
    written(&mut app, &format!(r#"{{"path":"returns/0/rack","value":{RETURN}}}"#));
    written(&mut app, r#"{"path":"returns/0/rack/0/wet","value":0.8}"#);
    let set = revision(&mut app);
    written(&mut app, r#"{"path":"returns/0/rack/0","move":2}"#);
    let undone = undo(&mut app, set);
    assert!(!undone.failed, "wanted the wet written on the return's first delay undone though it moved to returns/0/rack/2 since, got {}", undone.text);
    let wets: Vec<f64> = rows(&mut app, "returns/0").into_iter().map(|(_, _, wet)| wet).collect();
    assert_eq!(wets, vec![0.4, 0.5, 0.3], "wanted wet 0.3 back on the return's first delay, now last");

    let mut app = opened(RACK);
    written(&mut app, r#"{"path":"tracks/0/rack/3/wet","value":0.9}"#);
    let set = revision(&mut app);
    let reverb = ids(&mut app, "tracks/0")[3].clone();
    written(&mut app, r#"{"path":"tracks/0/rack/3","value":null}"#);
    let before = rows(&mut app, "tracks/0");
    let refused = undo(&mut app, set);
    let named = format!("Revision {set} stays: tracks/0/rack/{reverb} (removed) changed since");
    assert!(refused.failed && refused.text.starts_with(&named), "wanted the undo of the reverb's wet refused as {named:?}, the reverb removed since, got {}", refused.text);
    assert_eq!(rows(&mut app, "tracks/0"), before, "wanted the refused undo to leave the rack as it stood");
}

fn reference(app: &mut App, path: &str, key: &str) -> Option<f64> {
    read(app, path).get(key).and_then(Json::as_f64)
}

#[test]
fn an_undo_that_would_bring_back_a_follows_or_source_track_naming_a_track_removed_since_is_refused_naming_it() {
    let mut app = opened(RACK);
    written(&mut app, r#"{"path":"tracks/end","value":{"kind":"midi"}}"#);
    written(&mut app, r#"{"path":"tracks/2/follows","value":1}"#);
    written(&mut app, r#"{"path":"tracks/2/follows","value":null}"#);
    let cleared = revision(&mut app);
    let gone = String::from(read(&mut app, "tracks/1").get("id").and_then(Json::as_str).unwrap_or_default());
    written(&mut app, r#"{"path":"tracks/1","value":null}"#);
    let before = read(&mut app, "");
    let refused = undo(&mut app, cleared);
    let named = format!("Revision {cleared} stays: tracks/{gone} (removed) changed since");
    assert!(refused.failed && refused.text.starts_with(&named), "wanted the undo bringing back a follows on the track removed since refused as {named:?}, got {}", refused.text);
    assert_eq!(read(&mut app, "").write(), before.write(), "wanted the refused undo to change nothing");

    let mut app = opened(RACK);
    written(&mut app, r#"{"path":"tracks/end","value":{"kind":"midi"}}"#);
    written(&mut app, r#"{"path":"tracks/0/rack/end","value":{"kind":"gate","sourceTrack":2}}"#);
    assert_eq!(reference(&mut app, "tracks/0/rack/5", "sourceTrack"), Some(2.0), "wanted the gate keyed from tracks/2");
    written(&mut app, r#"{"path":"tracks/0/rack/5","value":null}"#);
    let removed = revision(&mut app);
    let gone = String::from(read(&mut app, "tracks/2").get("id").and_then(Json::as_str).unwrap_or_default());
    written(&mut app, r#"{"path":"tracks/2","value":null}"#);
    let before = read(&mut app, "");
    let refused = undo(&mut app, removed);
    let named = format!("Revision {removed} stays: tracks/{gone} (removed) changed since");
    assert!(refused.failed && refused.text.starts_with(&named), "wanted the undo bringing back a gate keyed from the track removed since refused as {named:?}, got {}", refused.text);
    assert_eq!(read(&mut app, "").write(), before.write(), "wanted the refused undo to change nothing");
}

#[test]
fn an_undo_that_would_remove_a_track_a_follows_or_source_track_written_since_names_is_refused_naming_it_where_it_sits_now() {
    let mut app = opened(RACK);
    written(&mut app, r#"{"path":"tracks/1","insert":{"kind":"midi"}}"#);
    let added = revision(&mut app);
    written(&mut app, r#"{"edits":[{"path":"tracks/2/follows","value":1},{"path":"tracks/0/rack/end","value":{"kind":"gate","sourceTrack":1}}]}"#);
    let before = read(&mut app, "");
    let refused = undo(&mut app, added);
    let named = format!("Revision {added} stays: tracks/0/rack/5/sourceTrack, tracks/2/follows changed since");
    assert!(refused.failed && refused.text.starts_with(&named), "wanted the undo removing the track followed and keyed from since refused as {named:?}, got {}", refused.text);
    assert_eq!(read(&mut app, "").write(), before.write(), "wanted the refused undo to change nothing");

    let mut app = opened(RACK);
    written(&mut app, r#"{"edits":[{"path":"tracks/0","insert":{"kind":"midi"}},{"path":"tracks/1/rack/2","insert":{"kind":"delay","wet":0.2}}]}"#);
    let added = revision(&mut app);
    written(&mut app, &format!(r#"{{"path":"tracks/1/curves","value":[{}]}}"#, CURVE.replacen('{', r#"{"row":2,"#, 1)));
    let refused = undo(&mut app, added);
    let named = format!("Revision {added} stays: tracks/1/curves/0 changed since");
    assert!(refused.failed && refused.text.starts_with(&named), "wanted the undo removing the delay a curve was laid on since refused as {named:?}, naming the curve where it sits now, got {}", refused.text);
}

fn swapped() -> (App, u64) {
    let mut app = opened(RACK);
    let at = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":4}"#);
    written(&mut app, r#"{"path":"tracks/0/rack/3","move":2}"#);
    (app, at)
}

#[test]
fn a_guarded_curve_or_lfo_is_judged_against_the_row_its_row_named_at_the_revision() {
    let lanes = [
        ("curves", format!("[{}]", CURVE.replacen('{', r#"{"row":2,"#, 1)), "tracks/0/rack/2 (the row at tracks/0/rack/4 then)"),
        ("lfos", String::from(r#"[{"row":4,"param":"wet","amount":0.5}]"#), "tracks/0/rack/4 (the row at tracks/0/rack/2 then)"),
    ];
    for (list, value, named) in lanes {
        let (mut app, at) = swapped();
        let refused = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/{list}","value":{value},"unchangedSince":{at}}}"#));
        assert!(refused.failed && refused.text.contains(named), "wanted {list} written on a row by its index refused naming {named}, the two delays having traded places since, got {}", refused.text);
        assert!(aimed(&mut app, list).is_empty(), "wanted the refused write to leave tracks/0/{list} empty");
    }
    let (mut app, at) = swapped();
    let taken = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/curves","value":[{}],"unchangedSince":{at}}}"#, CURVE.replacen('{', r#"{"row":3,"#, 1)));
    assert!(!taken.failed, "wanted a guarded curve on the reverb, which held rack/3 then too, taken, got {}", taken.text);

    let mut app = opened(RACK);
    written(&mut app, &format!(r#"{{"path":"tracks/0/curves","value":[{}]}}"#, CURVE.replacen('{', r#"{"row":3,"#, 1)));
    let at = revision(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":4}"#);
    written(&mut app, r#"{"path":"tracks/0/rack/3","move":2}"#);
    let refused = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/curves/0/row","value":2,"unchangedSince":{at}}}"#));
    let named = "tracks/0/rack/2 (the row at tracks/0/rack/4 then)";
    assert!(refused.failed && refused.text.contains(named), "wanted a curve's row written by index refused naming {named}, got {}", refused.text);
    assert_eq!(aimed(&mut app, "curves"), vec![3.0], "wanted the refused write to leave the curve on the reverb");
}

#[test]
fn a_row_an_earlier_edit_of_a_guarded_write_moved_is_judged_by_where_it_sat_before_the_write() {
    let mut app = opened(RACK);
    let at = revision(&mut app);
    let taken = call(&mut app, "write", &format!(r#"{{"edits":[{{"path":"tracks/0/rack/2","move":4}},{{"path":"tracks/0/rack/4/wet","value":0.9}}],"unchangedSince":{at}}}"#));
    assert!(!taken.failed, "wanted a guarded write moving the first delay to rack/4 and then setting its wet there taken, nothing having changed since, got {}", taken.text);
    let wets: Vec<f64> = rows(&mut app, "tracks/0").into_iter().map(|(_, _, wet)| wet).collect();
    assert_eq!(wets, vec![-1.0, -1.0, 0.4, 0.5, 0.9], "wanted the first delay moved last with wet 0.9");
}
