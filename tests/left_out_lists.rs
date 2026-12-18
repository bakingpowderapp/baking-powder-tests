use bp::app::App;
use bp::arp::Arp;
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{Project, Track};
use support::{LEVEL, call, core, effect, fixed_ids, midi};

const ROW: &str = "tracks/0/rack/1";
const UNCHANGED: &str = "(unchanged)";
const KEPT_DIFFERENTLY: &str = "Kept differently";
const NONE_KEPT: &str = "none kept";
const RATE_HZ: f64 = 0.7;
const DEFAULT_RATE_HZ: f64 = 0.5;
const SET_BANDS: usize = 4;
const CROSSOVERS: [f64; 3] = [120.0, 800.0, 5000.0];
const MOVED_CROSSOVER: f64 = 900.0;
const LEVELS: [f64; 4] = [1.0, 0.0, 0.0, 0.0];
const LEVEL_WRITTEN: f64 = 0.5;
const EQ_BANDS: usize = 8;

fn opened(track: Track) -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), ..track }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn fresh(kind: &str) -> App {
    let mut app = opened(Track { rack: vec![effect(Kind::Utility)], ..Track::audio() });
    taken(&mut app, "tracks/0/rack/end", &format!(r#"{{"kind":"{kind}"}}"#));
    assert_eq!(read(&mut app, &format!("{ROW}/kind")).as_str(), Some(kind), "wanted a fresh {kind} at {ROW}");
    app
}

fn cored() -> App {
    opened(Track { rack: vec![midi(Arp::DEFAULT), core(LEVEL)], ..Track::blank() })
}

fn write(app: &mut App, path: &str, value: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#))
}

fn taken(app: &mut App, path: &str, value: &str) -> String {
    let reply = write(app, path, value);
    assert!(!reply.failed, "wanted {value} written at {path}, got {}", reply.text);
    reply.text
}

fn refused(app: &mut App, path: &str, value: &str) -> String {
    let reply = write(app, path, value);
    assert!(reply.failed, "wanted {value} at {path} refused, got {}", reply.text);
    reply.text
}

fn read_reply(app: &mut App, path: &str) -> Reply {
    call(app, "read", &format!(r#"{{"path":"{path}"}}"#))
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = read_reply(app, path);
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn value(app: &mut App, path: &str) -> Json {
    let read = read(app, path);
    match read.get("stored").and_then(Json::as_bool) {
        Some(false) => read.get("default").cloned().unwrap_or_else(|| panic!("wanted {path}'s default named, got {}", read.write())),
        _ => read,
    }
}

fn stored(app: &mut App, path: &str) -> Json {
    let read = read(app, path);
    assert_ne!(read.get("stored").and_then(Json::as_bool), Some(false), "wanted {path} stored, got {}", read.write());
    read
}

fn keys(row: &Json) -> Vec<String> {
    match row {
        Json::Object(fields) => fields.iter().map(|(key, _)| key.clone()).collect(),
        _ => Vec::new(),
    }
}

fn numbers(json: &Json) -> Vec<f64> {
    json.as_array().unwrap_or(&[]).iter().filter_map(Json::as_f64).collect()
}

fn saved_row(app: &mut App) -> String {
    let mut row = read(app, ROW);
    if let Json::Object(fields) = &mut row {
        fields.retain(|(key, _)| key != "id");
    }
    row.write()
}

#[test]
fn a_band_setting_written_on_a_fresh_phaser_n_lands_and_reads_back() {
    let mut app = fresh("phaser-n");
    let path = format!("{ROW}/bands/0/rateHz");
    assert_eq!(value(&mut app, &path).as_f64(), Some(DEFAULT_RATE_HZ), "wanted a fresh phaser-n's first band read at its default rate");
    let reply = taken(&mut app, &path, &RATE_HZ.to_string());
    assert!(!reply.contains(KEPT_DIFFERENTLY), "wanted {RATE_HZ} kept as written, got {reply}");
    assert_eq!(stored(&mut app, &path).as_f64(), Some(RATE_HZ), "wanted the written rate read back as stored");
}

#[test]
fn a_band_default_written_back_changes_nothing_and_folds_the_bands_away() {
    let mut app = fresh("phaser-n");
    let shape = saved_row(&mut app);
    let path = format!("{ROW}/bands/0/rateHz");
    let reply = taken(&mut app, &path, &DEFAULT_RATE_HZ.to_string());
    assert!(reply.contains(UNCHANGED) && !reply.contains(KEPT_DIFFERENTLY), "wanted the default written to a fresh band answered {UNCHANGED} with no {KEPT_DIFFERENTLY} line, got {reply}");
    assert!(!keys(&read(&mut app, ROW)).contains(&String::from("bands")), "wanted the row read with no bands");
    taken(&mut app, &path, &RATE_HZ.to_string());
    let back = taken(&mut app, &path, &DEFAULT_RATE_HZ.to_string());
    assert!(!back.contains(KEPT_DIFFERENTLY), "wanted the default written back over {RATE_HZ} kept, got {back}");
    assert_eq!(saved_row(&mut app), shape, "wanted the row's saved shape back as it was fresh, its bands folded away again");
}

#[test]
fn a_band_past_the_set_count_is_refused_by_write_and_read_alike() {
    let mut app = fresh("phaser-n");
    let shape = saved_row(&mut app);
    let path = format!("{ROW}/bands/{SET_BANDS}/rateHz");
    let set = format!("{ROW}/bands holds a set {SET_BANDS} items");
    let written = refused(&mut app, &path, &RATE_HZ.to_string());
    assert!(written.contains(&set) && written.contains(&format!("none at {SET_BANDS}")), "wanted the write refused naming the set {SET_BANDS} bands, got {written}");
    let reading = read_reply(&mut app, &path);
    assert!(reading.failed, "wanted the read of {path} refused, got {}", reading.text);
    assert!(reading.text.contains(&set) && reading.text.contains(&format!("none at {SET_BANDS}")), "wanted the read refused as the write was, got {}", reading.text);
    assert_eq!(saved_row(&mut app), shape, "wanted the row unchanged");
}

#[test]
fn a_list_that_holds_nothing_refuses_a_read_of_its_first_item() {
    let mut app = opened(Track::audio());
    let reading = read_reply(&mut app, "tracks/0/clips/0");
    assert!(reading.failed, "wanted a read of a clip on a track with none refused, got {}", reading.text);
    assert!(reading.text.contains("a list of 0"), "wanted the refusal to say the clips are a list of 0, got {}", reading.text);
    for lane in ["curves", "lfos"] {
        let reading = read_reply(&mut app, &format!("tracks/0/{lane}/0"));
        assert!(reading.failed, "wanted a read of {lane}/0 on a track with none refused, got {}", reading.text);
    }
}

#[test]
fn a_crossover_reads_at_its_default_and_a_write_there_lands() {
    let mut app = fresh("phaser-n");
    assert_eq!(value(&mut app, &format!("{ROW}/crossoversHz/1")).as_f64(), Some(CROSSOVERS[1]), "wanted the second crossover read at its default {}", CROSSOVERS[1]);
    let reply = taken(&mut app, &format!("{ROW}/crossoversHz/1"), &MOVED_CROSSOVER.to_string());
    assert!(!reply.contains(KEPT_DIFFERENTLY), "wanted {MOVED_CROSSOVER} kept, got {reply}");
    assert_eq!(numbers(&stored(&mut app, &format!("{ROW}/crossoversHz"))), [CROSSOVERS[0], MOVED_CROSSOVER, CROSSOVERS[2]], "wanted only the second crossover moved");
}

#[test]
fn the_crossovers_written_whole_at_their_defaults_draw_no_warning() {
    let mut app = fresh("phaser-n");
    let shape = saved_row(&mut app);
    let listed = format!("[{}]", CROSSOVERS.map(|hz| hz.to_string()).join(","));
    let reply = taken(&mut app, &format!("{ROW}/crossoversHz"), &listed);
    assert!(!reply.contains(KEPT_DIFFERENTLY) && !reply.contains(NONE_KEPT), "wanted the default crossovers written with no warning, got {reply}");
    assert_eq!(saved_row(&mut app), shape, "wanted the default crossovers folded away");
}

#[test]
fn null_at_an_eq_band_is_refused_with_what_to_write_instead() {
    let mut app = fresh("eq");
    let shape = saved_row(&mut app);
    let path = format!("{ROW}/bands/2");
    let reply = refused(&mut app, &path, "null");
    assert!(reply.contains(&format!("holds a set {EQ_BANDS} items")) && reply.contains("write {} there to reset it"), "wanted null at {path} refused, saying the bands keep their number and to write {{}} instead, got {reply}");
    assert_eq!(saved_row(&mut app), shape, "wanted the EQ unchanged");
    let reset = taken(&mut app, &path, "{}");
    assert!(!reset.contains(KEPT_DIFFERENTLY), "wanted {{}} at {path} taken as the reply said, got {reset}");
    assert_eq!(saved_row(&mut app), shape, "wanted the band reset to its defaults, folding away");
}

#[test]
fn a_band_pass_band_of_an_eq_and_a_band_level_of_a_parallel_row_both_land() {
    let mut app = fresh("eq");
    let path = format!("{ROW}/bandPass/bands/1/level");
    let reply = taken(&mut app, &path, &LEVEL_WRITTEN.to_string());
    assert!(!reply.contains(KEPT_DIFFERENTLY), "wanted {LEVEL_WRITTEN} kept at {path}, got {reply}");
    assert_eq!(stored(&mut app, &path).as_f64(), Some(LEVEL_WRITTEN), "wanted the band-pass band's level read back");
    let mut app = fresh("parallel");
    let path = format!("{ROW}/bands/2/level");
    let reply = taken(&mut app, &path, &LEVEL_WRITTEN.to_string());
    assert!(!reply.contains(KEPT_DIFFERENTLY), "wanted {LEVEL_WRITTEN} kept at {path}, got {reply}");
    assert_eq!(stored(&mut app, &path).as_f64(), Some(LEVEL_WRITTEN), "wanted the parallel row's third band level read back");
}

#[test]
fn one_level_of_a_core_oscillator_lands_and_the_others_keep_theirs() {
    let mut app = cored();
    let shape = saved_row(&mut app);
    let path = format!("{ROW}/osc1/levels");
    assert_eq!(value(&mut app, &format!("{path}/2")).as_f64(), Some(LEVELS[2]), "wanted the third level read at its default");
    let reply = taken(&mut app, &format!("{path}/2"), &LEVEL_WRITTEN.to_string());
    assert!(!reply.contains(KEPT_DIFFERENTLY), "wanted {LEVEL_WRITTEN} kept, got {reply}");
    assert_eq!(numbers(&stored(&mut app, &path)), [LEVELS[0], LEVELS[1], LEVEL_WRITTEN, LEVELS[3]], "wanted the third level written and the others kept at their defaults");
    let back = taken(&mut app, &format!("{path}/2"), &LEVELS[2].to_string());
    assert!(!back.contains(KEPT_DIFFERENTLY), "wanted the default written back kept, got {back}");
    assert_eq!(saved_row(&mut app), shape, "wanted the levels folded away again once back at their defaults");
}
