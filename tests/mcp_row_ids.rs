use bp::app::App;
use bp::arp::Arp;
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::project::Project;
use support::{HEIGHT, LEVEL, WIDTH, call, core, effect, midi};

const QUIET: f64 = 0.5;
const DRAWN: &str = "kept a fresh id, drawn when written";

fn song() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(2);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Delay), effect(Kind::Reverb), effect(Kind::Delay)];
    project.tracks[1].rack = vec![midi(Arp::DEFAULT), core(LEVEL), core(QUIET), effect(Kind::Chorus)];
    project
}

fn open() -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0}}", song().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn written(app: &mut App, args: &str) -> String {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
    reply.text
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn rows(app: &mut App, track: usize) -> Vec<Json> {
    read(app, &format!("tracks/{track}/rack")).as_array().map(<[Json]>::to_vec).unwrap_or_default()
}

fn id(row: &Json) -> String {
    String::from(row.get("id").and_then(Json::as_str).unwrap_or_else(|| panic!("wanted every row read with its id, got {}", row.write())))
}

fn ids(app: &mut App, track: usize) -> Vec<String> {
    rows(app, track).iter().map(id).collect()
}

fn kinds(app: &mut App, track: usize) -> Vec<String> {
    rows(app, track).iter().map(|row| String::from(row.get("kind").and_then(Json::as_str).unwrap_or("?"))).collect()
}

fn without_id(row: &Json) -> Json {
    match row {
        Json::Object(fields) => Json::Object(fields.iter().filter(|(key, _)| key != "id").cloned().collect()),
        other => other.clone(),
    }
}

fn revision(app: &mut App) -> u64 {
    read(app, "").get("revision").and_then(Json::as_f64).expect("wanted the read to give its revision") as u64
}

fn quiet_about_ids(reply: &str) -> bool {
    !reply.contains("/id") && !reply.contains("Kept differently") && !reply.contains("landed elsewhere")
}

#[test]
fn a_rack_written_back_reordered_keeps_each_sent_id_on_its_row_and_rows_sent_without_ids_take_the_rest_by_kind() {
    let mut app = open();
    let before = rows(&mut app, 0);
    let reordered = Json::Array(vec![before[0].clone(), before[1].clone(), before[4].clone(), without_id(&before[3]), without_id(&before[2])]);
    let reply = written(&mut app, &format!(r#"{{"path":"tracks/0/rack","value":{}}}"#, reordered.write()));
    assert_eq!(ids(&mut app, 0), [&before[0], &before[1], &before[4], &before[3], &before[2]].map(id), "wanted the second delay sent with its id to keep it where the first stood, and the reverb and first delay sent without theirs to take theirs back");
    assert!(quiet_about_ids(&reply), "wanted the reordered rack to say nothing of ids or rows landing elsewhere, got {reply}");
    let whole = read(&mut app, "");
    let again = written(&mut app, &format!(r#"{{"path":"","value":{}}}"#, whole.write()));
    assert!(again.contains("(unchanged)") && quiet_about_ids(&again), "wanted the whole song read and written back to change nothing and say nothing of ids, got {again}");
}

#[test]
fn a_whole_rack_written_without_ids_with_a_row_inserted_keeps_every_standing_rows_id_each_core_by_its_seed() {
    let mut app = open();
    let (before, cored) = (rows(&mut app, 0), rows(&mut app, 1));
    let chorus = json::parse(r#"{"kind":"chorus"}"#).expect("wanted the chorus row to parse");
    let rack: Vec<Json> = [&before[0], &before[1], &before[2]].into_iter().map(without_id).chain([chorus]).chain([&before[3], &before[4]].into_iter().map(without_id)).collect();
    let swapped: Vec<Json> = [&cored[0], &cored[2], &cored[1], &cored[3]].into_iter().map(without_id).collect();
    let reply = written(&mut app, &format!(r#"{{"edits":[{{"path":"tracks/0/rack","value":{}}},{{"path":"tracks/1/rack","value":{}}}]}}"#, Json::Array(rack).write(), Json::Array(swapped).write()));
    let after = ids(&mut app, 0);
    assert_eq!(kinds(&mut app, 0), ["midi", "core", "delay", "chorus", "reverb", "delay"], "wanted the rack as written");
    assert_eq!([&after[0], &after[1], &after[2], &after[4], &after[5]].map(String::clone), before.iter().map(id).collect::<Vec<_>>().as_slice(), "wanted every standing row, each delay in its order, to keep its id through an id-less rewrite of the rack");
    assert!(!before.iter().any(|row| id(row) == after[3]), "wanted the chorus written in to be a new row with an id of its own, got {}", after[3]);
    assert_eq!(ids(&mut app, 1), [&cored[0], &cored[2], &cored[1], &cored[3]].map(id), "wanted each Core written without its id, the second first, to be the Core holding its seed");
    assert!(quiet_about_ids(&reply), "wanted the rewrite to say nothing of ids, got {reply}");
}

#[test]
fn a_row_written_without_its_id_at_its_own_path_stays_the_same_row() {
    let mut app = open();
    let before = ids(&mut app, 0);
    let write = r#"{"path":"tracks/0/rack/4","value":{"kind":"delay","wet":0.4}}"#;
    let preview = written(&mut app, &write.replacen('{', r#"{"preview":true,"#, 1));
    assert!(preview.contains("tracks/0/rack/4/wet: was nothing, now 0.4") && quiet_about_ids(&preview), "wanted the preview to show the wet change and nothing of the row's id, got {preview}");
    let at = revision(&mut app);
    let reply = written(&mut app, write);
    assert_eq!(ids(&mut app, 0), before, "wanted the second delay, rewritten at its own path without its id, to keep its id, and the first delay its own");
    assert!(!reply.contains('\n'), "wanted the row rewritten with no further line, got {reply}");
    let since = call(&mut app, "read", &format!(r#"{{"path":"tracks/0","since":{at}}}"#)).text;
    assert!(since.contains(r#""path": "tracks/0/rack/4/wet""#) && !since.contains("/id"), "wanted the changes since to name the wet alone, got {since}");
    let undo = call(&mut app, "undo", &format!(r#"{{"revision":{}}}"#, at + 1));
    assert!(!undo.failed, "wanted the write undone, got {}", undo.text);
    assert_eq!(ids(&mut app, 0), before, "wanted the undo to leave every row its id");
    assert_eq!(rows(&mut app, 0)[4].get("wet"), None, "wanted the undo to take the wet back to its default");
}

#[test]
fn every_row_written_that_is_not_a_standing_one_draws_a_fresh_id_and_the_reply_names_each_id_sent_where_the_row_ends() {
    let mut app = open();
    let (own, other) = (ids(&mut app, 0), ids(&mut app, 1));
    let copy = without_id(&read(&mut app, "tracks/1"));
    let edits = format!(
        r#""edits":[{{"path":"tracks/0/rack/5","value":{{"kind":"delay","id":"{}"}}}},{{"path":"tracks/1/rack/4","value":{{"kind":"delay","id":"{}"}}}},{{"path":"tracks/1/rack/5","value":{{"kind":"reverb","id":"zq9x"}}}},{{"path":"tracks/1/rack/3","insert":{{"kind":"chorus","id":"{}"}}}},{{"path":"tracks/0/rack/3/kind","value":"chorus"}},{{"path":"tracks/0/rack/6","insert":{{"kind":"chorus","id":"zq8x"}}}},{{"path":"tracks/2","insert":{}}}]"#,
        own[2], own[4], other[3], copy.write()
    );
    let preview = written(&mut app, &format!(r#"{{"preview":true,{edits}}}"#));
    for line in [
        format!("tracks/0/rack/5/id: sent \"{}\", {DRAWN}, as tracks/0/rack/2 held id {} before this write and keeps it", own[2], own[2]),
        format!("tracks/1/rack/3/id: sent \"{}\", {DRAWN}, as tracks/1/rack/4 held id {} before this write and keeps it", other[3], other[3]),
        format!("tracks/1/rack/5/id: sent \"{}\", {DRAWN}, as tracks/0/rack/4 held id {} before this write and keeps it", own[4], own[4]),
        format!("tracks/1/rack/6/id: sent \"zq9x\", {DRAWN}, as no row of tracks/1/rack held id zq9x before this write"),
        format!("tracks/2/rack/0/id: sent \"{}\", {DRAWN}, as tracks/1/rack/0 held id {} before this write and keeps it", other[0], other[0]),
    ] {
        assert!(preview.contains(&line), "wanted the preview to say {line}, got {preview}");
    }
    let reply = written(&mut app, &format!("{{{edits}}}"));
    let (now, beside, copied) = (ids(&mut app, 0), ids(&mut app, 1), ids(&mut app, 2));
    assert_eq!(kinds(&mut app, 0), ["midi", "core", "delay", "chorus", "delay", "delay", "chorus"], "wanted tracks/0 as written");
    assert_eq!([&now[0], &now[1], &now[2], &now[4]], [&own[0], &own[1], &own[2], &own[4]], "wanted every row standing on tracks/0 but the one given another kind to keep its id");
    assert_eq!(now[6], "zq8x", "wanted the row inserted with an id no row holds to keep it, as a pasted row does");
    assert_eq!([&beside[0], &beside[1], &beside[2], &beside[4]], [&other[0], &other[1], &other[2], &other[3]], "wanted every row standing on tracks/1 to keep its id, the chorus below the copy inserted above it");
    let fresh: Vec<&String> = [&now[3], &now[5], &beside[3], &beside[5], &beside[6]].into_iter().chain(&copied).collect();
    assert!(fresh.iter().all(|id| !own.contains(id) && !other.contains(id) && id.as_str() != "zq9x"), "wanted the row of another kind, each copy, the row from another rack, the row with a foreign id and every row of the track added given a fresh id, got {fresh:?}");
    for line in [
        format!("tracks/0/rack/5/id: sent \"{}\", kept \"{}\", as tracks/0/rack/2 held id {} before this write and keeps it", own[2], now[5], own[2]),
        format!("tracks/1/rack/3/id: sent \"{}\", kept \"{}\", as tracks/1/rack/4 held id {} before this write and keeps it", other[3], beside[3], other[3]),
        format!("tracks/1/rack/5/id: sent \"{}\", kept \"{}\", as tracks/0/rack/4 held id {} before this write and keeps it", own[4], beside[5], own[4]),
        format!("tracks/1/rack/6/id: sent \"zq9x\", kept \"{}\", as no row of tracks/1/rack held id zq9x before this write", beside[6]),
    ]
    .into_iter()
    .chain((0..4).map(|row| format!("tracks/2/rack/{row}/id: sent \"{}\", kept \"{}\", as tracks/1/rack/{} held id {} before this write and keeps it", other[row], copied[row], row + usize::from(row == 3), other[row])))
    {
        assert!(reply.contains(&line), "wanted the reply to say {line}, got {reply}");
    }
    let told = reply.lines().filter(|line| line.contains("/id: ")).count();
    assert_eq!(told, 8, "wanted a line for each id sent and not kept, and none for the row given another kind or the id kept on insert, got {reply}");
}
