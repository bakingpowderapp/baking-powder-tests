use bp::app::App;
use bp::arp::Arp;
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::project::Project;
use support::{HEIGHT, LEVEL, WIDTH, call, core, effect, midi};

const KEPT: &str = "Kept differently";
const PAIRED: &str = "Tracks written without an id, paired with those before this write:";
const SLOPE: &str = "tracks/0/rack/2/bands/0/squeeze/detectSlope";
const CURVE: &str = "tracks/0/rack/2/bands/0/curve";
const SLOT: &str = "tracks/0/rack/1/osc1/shapes/2";
const SHAPES: &str = "tracks/0/rack/1/osc1/shapes";
const STORED_SHAPES: &str = r#"["saw", "square", "square", "sine"]"#;
const SLOPES: &str = r#"send one of "24", "12""#;
const NAMES: [&str; 3] = ["Low", "Middle", "High"];

fn picks() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Freak)];
    project
}

fn named() -> Project {
    let mut project = Project::new();
    while project.tracks.len() < NAMES.len() {
        project.add_midi_track(project.tracks.len());
    }
    project.tracks.truncate(NAMES.len());
    for (track, name) in project.tracks.iter_mut().zip(NAMES) {
        track.name = String::from(name);
        track.rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Delay)];
    }
    project.seed();
    project
}

fn open(project: &Project) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":0}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn written(app: &mut App, path: &str, value: &Json) -> String {
    let args = format!(r#"{{"path":"{path}","value":{}}}"#, value.write());
    let reply = call(app, "write", &args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
    reply.text
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn held_at(app: &mut App, path: &str) -> Json {
    let (row, key) = path.rsplit_once('/').expect("wanted a path with a key");
    let parent = read(app, row);
    match key.parse::<usize>() {
        Ok(index) => parent.as_array().and_then(|items| items.get(index)).cloned().unwrap_or(Json::Null),
        Err(_) => parent.get(key).cloned().unwrap_or(Json::Null),
    }
}

fn ids(tracks: &Json) -> Vec<String> {
    tracks.as_array().unwrap_or(&[]).iter().map(|track| String::from(track.get("id").and_then(Json::as_str).unwrap_or_else(|| panic!("wanted every track read with its id, got {}", track.write())))).collect()
}

fn row_ids(tracks: &Json) -> Vec<Vec<String>> {
    let rack = |track: &Json| track.get("rack").and_then(Json::as_array).unwrap_or(&[]).iter().map(|row| String::from(row.get("id").and_then(Json::as_str).unwrap_or("?"))).collect();
    tracks.as_array().unwrap_or(&[]).iter().map(rack).collect()
}

fn without_track_ids(tracks: &Json) -> Vec<Json> {
    let bare = |track: &Json| match track {
        Json::Object(fields) => Json::Object(fields.iter().filter(|(key, _)| key != "id").cloned().collect()),
        other => other.clone(),
    };
    tracks.as_array().unwrap_or(&[]).iter().map(bare).collect()
}

fn renamed(track: &Json, name: &str) -> Json {
    match track {
        Json::Object(fields) => Json::Object(fields.iter().map(|(key, value)| (key.clone(), if key == "name" { Json::from(name) } else { value.clone() })).collect()),
        other => other.clone(),
    }
}

fn track_called(name: &str, kind: &str) -> Json {
    Json::Object(vec![(String::from("name"), Json::from(name)), (String::from("kind"), Json::from(kind))])
}

#[test]
fn a_pick_written_with_a_value_its_key_does_not_offer_keeps_what_it_held_and_the_reply_lists_what_it_offers() {
    let mut app = open(&picks());
    written(&mut app, SLOPE, &Json::from("12"));
    let reply = written(&mut app, SLOPE, &Json::from("bogus"));
    assert_eq!(held_at(&mut app, SLOPE), Json::from("12"), "wanted the detector slope to keep the 12 it held");
    let line = format!(r#"{SLOPE}: sent "bogus", kept "12"; {SLOPES}"#);
    assert!(reply.contains(KEPT) && reply.contains(&line), "wanted the reply to say under {KEPT} what was kept and what the key offers, as {line}, got {reply}");
}

#[test]
fn a_pick_held_at_its_default_written_with_a_value_its_key_does_not_offer_keeps_the_default() {
    let mut app = open(&picks());
    let reply = written(&mut app, SLOPE, &Json::from("bogus"));
    assert_eq!(held_at(&mut app, SLOPE), Json::Null, "wanted the detector slope left at its default, read as left out");
    let line = format!(r#"{SLOPE}: sent "bogus", kept the default 24; {SLOPES}"#);
    assert!(reply.contains(&line), "wanted the reply to say {line}, got {reply}");
}

#[test]
fn a_core_wave_slot_left_at_its_default_reads_and_writes_at_its_own_path_as_a_level_does() {
    let mut app = open(&picks());
    let level = call(&mut app, "read", r#"{"path":"tracks/0/rack/1/osc1/levels/2"}"#);
    assert!(!level.failed, "wanted a left-out level read at its own path, got {}", level.text);
    let slot = call(&mut app, "read", &format!(r#"{{"path":"{SLOT}"}}"#));
    assert!(!slot.failed && slot.text.contains("triangle"), "wanted the left-out third wave slot read at {SLOT} as its default triangle, as osc1/levels/2 reads, got {}", slot.text);
    written(&mut app, SLOT, &Json::from("square"));
    assert_eq!(held_at(&mut app, SLOT), Json::from("square"), "wanted the third wave slot written at its own path");
}

#[test]
fn a_core_wave_slot_written_with_a_wave_it_does_not_offer_keeps_the_wave_it_held() {
    let mut app = open(&picks());
    written(&mut app, SHAPES, &json::parse(STORED_SHAPES).expect("wanted the shapes to parse"));
    let reply = written(&mut app, SLOT, &Json::from("bogus"));
    assert_eq!(held_at(&mut app, SLOT), Json::from("square"), "wanted the Core's third wave slot to keep its square");
    let line = format!(r#"{SLOT}: sent "bogus", kept "square"; send one of "#);
    assert!(reply.contains(&line), "wanted the reply to say {line} and list the waves, got {reply}");
}

#[test]
fn a_core_wave_slot_written_by_the_label_its_face_shows_is_stored_as_its_name() {
    let mut app = open(&picks());
    written(&mut app, SHAPES, &json::parse(STORED_SHAPES).expect("wanted the shapes to parse"));
    let reply = written(&mut app, SLOT, &Json::from("HALF SINE"));
    assert_eq!(held_at(&mut app, SLOT), Json::from("half-sine"), "wanted HALF SINE stored as half-sine");
    assert!(!reply.contains(KEPT), "wanted HALF SINE taken as written, got {reply}");
}

#[test]
fn a_pick_written_by_the_label_its_face_shows_or_in_another_case_is_stored_as_its_name() {
    let mut app = open(&picks());
    for (path, sent, stored) in [(SLOPE, "12 db", "12"), (SLOPE, "24 DB", ""), (SLOPE, "12 DB", "12"), (CURVE, "FOLD", "fold"), (CURVE, "Hard Clip", "hard-clip"), (CURVE, "None", "")] {
        let reply = written(&mut app, path, &Json::from(sent));
        let held = held_at(&mut app, path);
        let wanted = if stored.is_empty() { Json::Null } else { Json::from(stored) };
        assert_eq!(held, wanted, "wanted {sent} written at {path} stored as {stored:?}, read as left out where that is its default");
        assert!(!reply.contains(KEPT), "wanted {sent} at {path} taken as written, with nothing kept differently, got {reply}");
    }
}

#[test]
fn a_row_written_whole_with_a_pick_its_key_does_not_offer_takes_the_default_and_the_reply_lists_what_it_offers() {
    let mut app = open(&picks());
    written(&mut app, SLOPE, &Json::from("12"));
    let row = json::parse(r#"{"kind":"freak","bands":[{"squeeze":{"detectSlope":"bogus"}}]}"#).expect("wanted the row to parse");
    let reply = written(&mut app, "tracks/0/rack/2", &row);
    assert_eq!(held_at(&mut app, SLOPE), Json::Null, "wanted the row written whole to take the default slope, as a key left out does");
    assert!(reply.contains(r#"sent "bogus""#) && reply.contains(SLOPES), "wanted the reply to name what was sent and say {SLOPES}, got {reply}");
}

#[test]
fn a_song_read_and_written_back_without_track_ids_keeps_every_track_and_every_row_id() {
    let mut app = open(&named());
    let song = read(&mut app, "");
    let tracks = song.get("tracks").cloned().expect("wanted the song read with its tracks");
    let bare = match &song {
        Json::Object(fields) => Json::Object(fields.iter().map(|(key, value)| (key.clone(), if key == "tracks" { Json::Array(without_track_ids(value)) } else { value.clone() })).collect()),
        other => other.clone(),
    };
    let reply = written(&mut app, "", &bare);
    let now = read(&mut app, "tracks");
    assert_eq!(ids(&now), ids(&tracks), "wanted every track to keep its id");
    assert_eq!(row_ids(&now), row_ids(&tracks), "wanted every row to keep its id");
    let line = format!("tracks/0 to tracks/{}, each the track there before", NAMES.len() - 1);
    assert!(reply.contains(PAIRED) && reply.contains(&line), "wanted the reply to say under {PAIRED:?} {line}, got {reply}");
}

#[test]
fn a_song_written_back_without_track_or_row_ids_keeps_every_row_id() {
    let mut app = open(&named());
    let tracks = read(&mut app, "tracks");
    let bare = support::without_row_ids(&Json::Array(without_track_ids(&tracks)));
    written(&mut app, "tracks", &bare);
    let now = read(&mut app, "tracks");
    assert_eq!(ids(&now), ids(&tracks), "wanted every track to keep its id");
    assert_eq!(row_ids(&now), row_ids(&tracks), "wanted each track's rows to pair within it by seed and kind and keep their ids");
}

#[test]
fn a_tracks_list_written_reordered_without_ids_finds_each_track_by_its_name() {
    let mut app = open(&named());
    let tracks = read(&mut app, "tracks");
    let was = ids(&tracks);
    let mut reordered = without_track_ids(&tracks);
    reordered.reverse();
    let reply = written(&mut app, "tracks", &Json::Array(reordered));
    let now = read(&mut app, "tracks");
    assert_eq!(ids(&now), [&was[2], &was[1], &was[0]].map(String::clone), "wanted each track found by its name");
    for (index, line) in [(0, format!("tracks/0 is tracks/{}, the track of its name, which was tracks/2", was[2])), (2, format!("tracks/2 is tracks/{}, the track of its name, which was tracks/0", was[0]))] {
        assert!(reply.contains(&line), "wanted the reply to say where tracks/{index} came from, as {line}, got {reply}");
    }
    assert!(reply.contains("tracks/1, the track there before"), "wanted the middle track said to be the one there before, got {reply}");
}

#[test]
fn a_renamed_track_written_without_an_id_takes_the_first_track_of_its_kind_no_other_took() {
    let mut app = open(&named());
    let tracks = read(&mut app, "tracks");
    let was = ids(&tracks);
    let bare = without_track_ids(&tracks);
    let written_tracks = vec![bare[2].clone(), renamed(&bare[0], "Other"), bare[1].clone()];
    let reply = written(&mut app, "tracks", &Json::Array(written_tracks));
    let now = read(&mut app, "tracks");
    assert_eq!(ids(&now), [&was[2], &was[0], &was[1]].map(String::clone), "wanted the renamed track to take the first midi track no track of its name took");
    let line = format!("tracks/1 is tracks/{}, the first midi track no other took, which was tracks/0", was[0]);
    assert!(reply.contains(&line), "wanted the reply to say {line}, got {reply}");
}

#[test]
fn a_track_written_with_an_id_keeps_it_and_one_of_the_same_name_without_an_id_takes_another() {
    let mut app = open(&named());
    let tracks = read(&mut app, "tracks");
    let was = ids(&tracks);
    let bare = without_track_ids(&tracks);
    let written_tracks = vec![tracks.as_array().expect("wanted the tracks as a list")[1].clone(), bare[1].clone(), bare[2].clone()];
    written(&mut app, "tracks", &Json::Array(written_tracks));
    let now = ids(&read(&mut app, "tracks"));
    assert_eq!(now, [&was[1], &was[0], &was[2]].map(String::clone), "wanted the track written with its id to be that track, and its namesake without one to take the midi track left over");
}

#[test]
fn a_track_written_without_an_id_that_partners_no_track_takes_a_fresh_id() {
    let mut app = open(&named());
    let tracks = read(&mut app, "tracks");
    let was = ids(&tracks);
    let mut written_tracks = without_track_ids(&tracks);
    written_tracks.push(track_called("Fresh", "audio"));
    written(&mut app, "tracks", &Json::Array(written_tracks));
    let now = ids(&read(&mut app, "tracks"));
    assert_eq!(now[..NAMES.len()], was[..], "wanted the tracks the song held kept by name");
    assert!(!was.contains(&now[NAMES.len()]) && now[NAMES.len()].len() == 4, "wanted the audio track, with no audio track to partner, given a fresh id, got {}", now[NAMES.len()]);
}

#[test]
fn a_track_the_song_held_that_no_track_written_takes_is_removed_and_the_reply_says_so() {
    let mut app = open(&named());
    let tracks = read(&mut app, "tracks");
    let was = ids(&tracks);
    let bare = without_track_ids(&tracks);
    let reply = written(&mut app, "tracks", &Json::Array(vec![bare[0].clone(), bare[1].clone()]));
    assert_eq!(ids(&read(&mut app, "tracks")), was[..2], "wanted the first two tracks kept");
    let line = format!("tracks/{} {}, which was tracks/2, is removed, no track written taking its place", was[2], NAMES[2]);
    assert!(reply.contains(&line), "wanted the reply to say {line}, got {reply}");
}
