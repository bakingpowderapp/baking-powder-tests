use bp::app::App;
use bp::fx::{Kind, Slot};
use bp::json::{self, Json};
use bp::project::{Project, Row, Track};
use support::{call, fixed_ids};

const NAMES: [&str; 4] = ["A", "B", "C", "D"];
const A: &str = "t000";
const B: &str = "t001";
const C: &str = "t002";
const D: &str = "t003";
const HINT: &str = "or name a track by its id to write it wherever it sits";
const GAIN_PAST: &str = r#"{"path":"tracks/0/gain","value":99}"#;
const GAIN_KEPT: &str = "tracks/0/gain: sent 99, kept 2";
const NOTHING: &str = "Nothing would change";
const B_THEN_AT_1: &str = "tracks/2 (the track at tracks/1 then)";
const C_THEN_AT_2: &str = "tracks/3 (the track at tracks/2 then)";
const A_THEN_AT_0: &str = "tracks/1 (the track at tracks/0 then)";

fn resumed(project: Project) -> App {
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn named(names: &[&str]) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, name) in names.iter().enumerate() {
        project.add_track_outside(at, Track { name: String::from(*name), ..Track::blank() });
    }
    project
}

fn effects() -> App {
    let mut project = named(&NAMES[..2]);
    project.tracks[0].rack.extend([Row::Effect(Slot::new(Kind::Freak)), Row::Effect(Slot::new(Kind::Delay))]);
    resumed(project)
}

fn served(app: &mut App, args: &str) -> (bool, String) {
    let reply = call(app, "write", args);
    (reply.failed, reply.text)
}

fn taken(app: &mut App, args: &str) -> String {
    let (failed, reply) = served(app, args);
    assert!(!failed, "wanted {args} taken, got {reply}");
    reply
}

fn previewed(args: &str) -> String {
    args.replacen('{', r#"{"preview":true,"#, 1)
}

fn guarded(args: &str, since: u64) -> String {
    args.replacen('{', &format!(r#"{{"unchangedSince":{since},"#), 1)
}

fn kept_differently(reply: &str) -> Vec<String> {
    reply.lines().skip_while(|line| !line.starts_with("Kept differently")).skip(1).take_while(|line| line.starts_with(' ')).map(|line| String::from(line.trim())).collect()
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn song(app: &mut App) -> Json {
    let reply = call(app, "read", "{}");
    let mut song = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted the song read as JSON, got {}", reply.text));
    if let Json::Object(fields) = &mut song {
        fields.retain(|(key, _)| key != "revision");
    }
    song
}

fn revision(app: &mut App) -> u64 {
    let reply = call(app, "read", "{}");
    json::parse(&reply.text).and_then(|song| song.get("revision").and_then(Json::as_f64)).unwrap_or_else(|| panic!("wanted the read to give its revision, got {}", reply.text)) as u64
}

fn follows(app: &mut App, track: &str) -> Option<f64> {
    read(app, &format!("tracks/{track}")).get("follows").and_then(Json::as_f64)
}

struct Moved {
    app: App,
    then: u64,
}

impl Moved {
    fn open() -> Moved {
        let mut project = named(&NAMES);
        project.tracks[2].rack.extend([Row::Effect(Slot::new(Kind::Parallel)), Row::Effect(Slot::new(Kind::Delay))]);
        let mut app = resumed(project);
        taken(&mut app, r#"{"path":"tracks/2/rack/2/bandCount","value":2}"#);
        for (clip, start) in [0, 4].into_iter().enumerate() {
            taken(&mut app, &format!(r#"{{"path":"tracks/2/clips/{clip}","value":{{"startBeat":{start},"lengthBeats":4,"notes":[{{"pitch":60,"startBeat":0,"lengthBeats":1}}]}}}}"#));
        }
        let then = revision(&mut app);
        taken(&mut app, r#"{"path":"tracks/3","move":0}"#);
        let order: Vec<String> = read(&mut app, "tracks").as_array().unwrap_or(&[]).iter().filter_map(|track| track.get("id")?.as_str().map(String::from)).collect();
        assert_eq!(order, [D, A, B, C], "wanted D moved from tracks/3 to tracks/0, A, B and C each one place down");
        Moved { app, then }
    }

    fn refused(&mut self, args: &str, named: &[&str], hint: bool) {
        let before = song(&mut self.app);
        let (failed, reply) = served(&mut self.app, &guarded(args, self.then));
        assert!(failed, "wanted {args} guarded by revision {} refused, got {reply}", self.then);
        for track in named {
            assert!(reply.contains(track), "wanted the refusal of {args} to name {track}, got {reply}");
        }
        assert_eq!(reply.contains(HINT), hint, "wanted the refusal of {args} {} naming a track by its id, got {reply}", if hint { "to offer" } else { "not to offer, as that would be refused too," });
        assert_eq!(song(&mut self.app), before, "wanted the refused {args} to leave the song as it was");
    }

    fn taken(&mut self, args: &str) -> String {
        let (failed, reply) = served(&mut self.app, &guarded(args, self.then));
        assert!(!failed, "wanted {args} guarded by revision {} taken, the tracks it names by id, got {reply}", self.then);
        reply
    }
}

#[test]
fn a_preview_says_sent_and_kept_for_a_gain_past_its_range_as_the_write_does() {
    let mut app = effects();
    let (failed, preview) = served(&mut app, &previewed(GAIN_PAST));
    assert!(!failed, "wanted the preview taken, got {preview}");
    assert!(preview.contains("tracks/0/gain: was nothing, now 2"), "wanted the preview's change line to give the gain the app keeps, got {preview}");
    assert_eq!(kept_differently(&preview), [GAIN_KEPT], "wanted the preview to say under Kept differently what the write says, got {preview}");
    let written = taken(&mut app, GAIN_PAST);
    assert_eq!(kept_differently(&written), [GAIN_KEPT], "wanted the write to say it sent 99 and kept 2, got {written}");
}

#[test]
fn a_preview_lists_under_kept_differently_each_line_its_write_gives() {
    let cases: [(&str, &[&str]); 9] = [
        (r#"{"path":"tracks/0/rack/2/crossoverSlope","value":13}"#, &[r#"tracks/0/rack/2/crossoverSlope: sent 13, kept the default 24; send one of "12", "24", "30", "linear""#]),
        (r#"{"path":"tracks/0/rack/2/crossoverSlope","value":12}"#, &[]),
        (r#"{"path":"tracks/0/rack/3/feedback","value":7}"#, &["tracks/0/rack/3/feedback: sent 7, kept 1"]),
        (r#"{"path":"tracks/0/nonsense","value":1}"#, &["tracks/0/nonsense: not a key here, so it does nothing"]),
        (r#"{"path":"tracks/1","value":{"name":"B","gain":99}}"#, &["tracks/1/gain: sent 99, kept 2"]),
        (r#"{"path":"tracks/0/rack/3","value":{"kind":"delay","feedback":9,"bogus":1}}"#, &["tracks/0/rack/3/feedback: sent 9, kept 1", "tracks/0/rack/3/bogus: not a key here, so it does nothing"]),
        (r#"{"path":"tracks/0/rack/end","insert":{"kind":"compressor","ratio":999}}"#, &["tracks/0/rack/4/ratio: sent 999, kept 20"]),
        (r#"{"edits":[{"path":"tracks/0/gain","value":99},{"path":"tracks/0","move":1}]}"#, &["tracks/1/gain: sent 99, kept 2"]),
        (r#"{"edits":[{"path":"tracks/0/gain","value":99},{"path":"tracks/1/pan","value":-9}]}"#, &[GAIN_KEPT, "tracks/1/pan: not a key here, so it does nothing"]),
    ];
    for (args, lines) in cases {
        let mut app = effects();
        let (failed, preview) = served(&mut app, &previewed(args));
        assert!(!failed, "wanted the preview of {args} taken, got {preview}");
        assert_eq!(kept_differently(&preview), lines, "wanted the preview of {args} to list under Kept differently what its write does, got {preview}");
        let written = taken(&mut app, args);
        assert_eq!(kept_differently(&written), lines, "wanted the write of {args} to list these under Kept differently, got {written}");
    }
}

#[test]
fn a_preview_of_marks_the_app_will_not_keep_says_so_and_that_nothing_would_change() {
    let cases: [(&str, &[&str]); 2] = [
        (r#"{"path":"playheadBeat","value":-5}"#, &["playheadBeat: sent -5, kept the default 0"]),
        (r#"{"edits":[{"path":"loopStartBeat","value":8},{"path":"loopEndBeat","value":4}]}"#, &["loopStartBeat 8 and loopEndBeat 4: no loop kept, as a loop takes loopStartBeat 0 or more and loopEndBeat after it"]),
    ];
    for (args, lines) in cases {
        let mut app = effects();
        let (failed, preview) = served(&mut app, &previewed(args));
        assert!(!failed, "wanted the preview of {args} taken, got {preview}");
        assert!(preview.lines().any(|line| line == NOTHING), "wanted the preview of {args} to say nothing would change, as the app keeps no such mark, got {preview}");
        assert_eq!(kept_differently(&preview), lines, "wanted the preview of {args} to say what the app keeps, got {preview}");
        let written = taken(&mut app, args);
        assert!(written.contains("(unchanged)"), "wanted the write of {args} to leave the song unchanged, got {written}");
        assert_eq!(kept_differently(&written), lines, "wanted the write of {args} to say what the app kept, got {written}");
    }
}

#[test]
fn a_follows_given_by_index_is_refused_when_the_track_there_sat_elsewhere_at_the_revision() {
    let mut moved = Moved::open();
    for value in ["2", r#""tracks/2""#] {
        moved.refused(&format!(r#"{{"path":"tracks/{B}/follows","value":{value}}}"#), &[B_THEN_AT_1], true);
    }
    for value in [format!(r#""{C}""#), format!(r#""tracks/{C}""#)] {
        let mut moved = Moved::open();
        moved.taken(&format!(r#"{{"path":"tracks/{B}/follows","value":{value}}}"#));
        assert_eq!(follows(&mut moved.app, B), Some(3.0), "wanted B to follow C, named by its id {value}, at tracks/3 where C now sits");
    }
}

#[test]
fn a_source_track_or_follows_by_index_in_a_row_or_track_written_anywhere_is_refused_when_its_track_moved() {
    let mut moved = Moved::open();
    for args in [
        format!(r#"{{"path":"tracks/{A}/rack/2","value":{{"kind":"gate","sourceTrack":2}}}}"#),
        format!(r#"{{"path":"tracks/{A}/rack/end","insert":{{"kind":"gate","sourceTrack":2}}}}"#),
        String::from(r#"{"path":"returns/0/rack/0","insert":{"kind":"gate","sourceTrack":2}}"#),
        String::from(r#"{"path":"master/rack/end","insert":{"kind":"gate","sourceTrack":2}}"#),
        format!(r#"{{"path":"tracks/{B}","value":{{"name":"B","follows":2}}}}"#),
    ] {
        moved.refused(&args, &[B_THEN_AT_1], true);
    }
    moved.taken(&format!(r#"{{"path":"tracks/{A}/rack/end","insert":{{"kind":"gate","sourceTrack":"{B}"}}}}"#));
    assert_eq!(read(&mut moved.app, &format!("tracks/{A}/rack/2/sourceTrack")).as_f64(), Some(2.0), "wanted A's gate keyed by B, named by its id, at tracks/2 where B now sits");
}

#[test]
fn a_follows_by_index_naming_a_track_added_since_is_refused_naming_it() {
    let mut app = resumed(named(&NAMES[..2]));
    let then = revision(&mut app);
    taken(&mut app, r#"{"path":"tracks/0","insert":{"name":"N"}}"#);
    let (failed, reply) = served(&mut app, &guarded(&format!(r#"{{"path":"tracks/{B}/follows","value":0}}"#), then));
    assert!(failed && reply.contains(&format!("changed since revision {then} at tracks/0;")) && reply.contains(HINT), "wanted B's follows 0 refused, naming tracks/0, added since revision {then}, and offering the track's id, got {reply}");
    assert_eq!(follows(&mut app, B), None, "wanted the refused write to leave B following nothing");
    let reply = taken(&mut app, &guarded(&format!(r#"{{"path":"tracks/{B}/follows","value":"{A}"}}"#), then));
    assert_eq!(follows(&mut app, B), Some(1.0), "wanted B to follow A, named by its id, at tracks/1 where A now sits, got {reply}");
}

#[test]
fn a_move_or_join_naming_a_moved_track_by_index_names_it_and_offers_no_id_that_would_be_refused_too() {
    let mut moved = Moved::open();
    moved.refused(&format!(r#"{{"path":"tracks/{A}","move":3}}"#), &[C_THEN_AT_2], false);
    moved.refused(r#"{"path":"tracks/1","move":3}"#, &[A_THEN_AT_0, C_THEN_AT_2], false);
    moved.refused(r#"{"join":["tracks/3/clips/0","tracks/3/clips/1"]}"#, &[C_THEN_AT_2], false);
    let mut app = resumed(named(&NAMES[..3]));
    let then = revision(&mut app);
    taken(&mut app, r#"{"path":"tracks/2","move":0}"#);
    taken(&mut app, r#"{"path":"tracks/1","move":2}"#);
    let before = song(&mut app);
    let (failed, reply) = served(&mut app, &guarded(&format!(r#"{{"edits":[{{"path":"tracks/{A}","value":null}},{{"path":"tracks/1/gain","value":0.5}}]}}"#), then));
    assert!(failed && !reply.contains(HINT), "wanted A removed by id and then tracks/1 written, C once A goes in the song at revision {then} and B in the song now, A and C having swapped since, refused, got {reply}");
    assert_eq!(song(&mut app), before, "wanted the refused write to leave the song as it was");
}

#[test]
fn a_band_or_a_folded_line_naming_a_moved_track_by_index_is_refused() {
    let mut moved = Moved::open();
    moved.refused(&format!(r#"{{"path":"tracks/{C}/rack/3","move":"tracks/3/rack/2/bands/1"}}"#), &[C_THEN_AT_2], true);
    moved.refused(&format!(r#"{{"path":"tracks/{D}/rack","value":"folded 2 rows, midi, core at tracks/1/rack"}}"#), &[A_THEN_AT_0], false);
    let reply = moved.taken(&format!(r#"{{"path":"tracks/{C}/rack/3","move":"tracks/{C}/rack/2/bands/1"}}"#));
    assert!(reply.contains("in tracks/3/rack/2/bands/1"), "wanted C's delay moved into band 1 of its own parallel row, named by C's id, got {reply}");
}

#[test]
fn a_folded_line_whose_source_changed_since_the_revision_is_refused() {
    let mut app = resumed(named(&NAMES[..2]));
    let then = revision(&mut app);
    let line = "folded 2 rows, midi, core at tracks/1/rack";
    taken(&mut app, &format!(r#"{{"path":"tracks/{B}/rack/1/level","value":0.3}}"#));
    let before = song(&mut app);
    let (failed, reply) = served(&mut app, &guarded(&format!(r#"{{"path":"tracks/{A}/rack","value":"{line}"}}"#), then));
    assert!(failed && reply.contains("at tracks/1/rack/1/level;"), "wanted A's rack written as {line} refused, B's Core level having changed since revision {then}, naming it, got {reply}");
    assert_eq!(song(&mut app), before, "wanted the refused write to leave A's rack as it was");
    let reply = taken(&mut app, &format!(r#"{{"path":"tracks/{A}/rack","value":"{line}"}}"#));
    assert!(!reply.contains("Nothing written"), "wanted the same folded line taken unguarded, got {reply}");
}
