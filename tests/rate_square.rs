use bp::app::App;
use bp::division::Division;
use bp::fx::params::{ChorusN, FlangerN, PhaserNStage};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::{Project, Row, Track};
use std::f64::consts::TAU;
use support::{BLOCK, SAMPLE_RATE, call, fixed_ids, one_stage};

const BPM: f64 = 120.0;
const SECONDS: f64 = 1.0;
const TONE_HZ: f64 = 700.0;
const LEVEL: f64 = 0.5;
const SLOW_HZ: f64 = 0.1;
const FAST_HZ: f64 = 5.0;
const WRITTEN_HZ: f64 = 2.0;
const UNHEARD: &str = "Kept, but not heard:";
const ROW: &str = "tracks/0/rack/2";
const SQUARES: [(&str, &str, &str); 3] = [
    ("chorus-n", r#"{"kind":"chorus-n"}"#, "tracks/0/rack/2"),
    ("flanger-n", r#"{"kind":"flanger-n"}"#, "tracks/0/rack/2"),
    ("phaser-n", r#"{"kind":"phaser-n"}"#, "tracks/0/rack/2/bands/0"),
];

type Stereo = [Vec<f32>; 2];

fn opened(row: &str) -> App {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(0, Track { name: String::from("one"), ..Track::blank() });
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    written(&mut app, "tracks/0/rack/end", row);
    app
}

fn written(app: &mut App, path: &str, value: &str) -> String {
    let args = format!(r#"{{"path":"{path}","value":{value}}}"#);
    let reply = call(app, "write", &args);
    assert!(!reply.failed, "wanted {args} taken, got {}", reply.text);
    reply.text
}

fn read(app: &mut App, path: &str) -> String {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    let read = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text));
    let unstored = read.get("stored").and_then(Json::as_bool) == Some(false);
    if unstored { read.get("default").unwrap_or_else(|| panic!("wanted {path}'s default named, got {}", reply.text)).write_at(0) } else { read.write_at(0) }
}

fn unheard(reply: &str) -> Vec<&str> {
    reply.lines().skip_while(|line| *line != UNHEARD).skip(1).take_while(|line| line.starts_with(' ')).map(str::trim).collect()
}

fn names(lines: &[&str], key: &str, shown_by: &str) -> bool {
    lines.iter().any(|line| line.starts_with(&format!("{key}:")) && line.contains(shown_by))
}

fn played(slot: &Slot) -> Stereo {
    let side: Vec<f32> = (0..(SECONDS * SAMPLE_RATE) as usize).map(|frame| (LEVEL * (TAU * TONE_HZ * frame as f64 / SAMPLE_RATE).sin()) as f32).collect();
    let (mut left, mut right) = (side.clone(), side);
    let mut effect = Effect::new(slot.kind(), SAMPLE_RATE, BLOCK);
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    [left, right]
}

fn swept(kind: Kind, sync: bool, division: Division, rate_hz: f64) -> Slot {
    match kind {
        Kind::ChorusN => Slot { params: Params::ChorusN(ChorusN { sync, division, rate_hz, ..ChorusN::DEFAULT }), ..Slot::new(kind) },
        Kind::FlangerN => Slot { params: Params::FlangerN(FlangerN { sync, division, rate_hz, ..FlangerN::DEFAULT }), ..Slot::new(kind) },
        _ => one_stage(PhaserNStage { sync, division, rate_hz, ..PhaserNStage::DEFAULT }),
    }
}

fn same(a: &Stereo, b: &Stereo) -> bool {
    a.iter().zip(b).all(|(x, y)| x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits()))
}

#[test]
fn sync_and_division_round_trip_through_a_write_and_a_save() {
    for (kind, row, at) in SQUARES {
        let mut app = opened(row);
        let fresh = read(&mut app, ROW);
        assert!(!fresh.contains("\"bands\""), "wanted a fresh {kind} added by kind alone with no bands stored, got {fresh}");
        assert_eq!((read(&mut app, &format!("{at}/sync")), read(&mut app, &format!("{at}/division"))), (String::from("false"), String::from("\"1/4\"")), "wanted a fresh {kind} free running, its division 1/4");
        written(&mut app, &format!("{at}/sync"), "true");
        written(&mut app, &format!("{at}/division"), "\"1/8\"");
        assert_eq!((read(&mut app, &format!("{at}/sync")), read(&mut app, &format!("{at}/division"))), (String::from("true"), String::from("\"1/8\"")), "wanted {kind}'s sync and division read back as written");
        let saved = read(&mut app, "tracks");
        let reopened = Project::from_json(&json::parse(&format!(r#"{{"kind":"project","tracks":{saved}}}"#)).expect("wanted the tracks to parse")).expect("wanted the tracks to open as a song");
        let row = reopened.tracks[0].rack[2].to_json().write_at(0);
        let again = Row::from_json(&json::parse(&row).expect("wanted the row to parse")).expect("wanted the row to read").to_json().write_at(0);
        assert_eq!(again, row, "wanted {kind} written and read again unchanged");
        assert!(row.contains("\"sync\": true") && row.contains("\"division\": \"1/8\""), "wanted {kind}'s sync and division kept through a save, got {row}");
    }
}

#[test]
fn rate_hz_written_while_synced_is_kept_but_not_heard() {
    for (kind, row, at) in SQUARES {
        let mut app = opened(row);
        let free = written(&mut app, &format!("{at}/rateHz"), &WRITTEN_HZ.to_string());
        assert!(!names(&unheard(&free), &format!("{at}/rateHz"), ""), "wanted rateHz written to a free running {kind} heard, got {free}");
        let division = written(&mut app, &format!("{at}/division"), "\"1/8\"");
        assert!(names(&unheard(&division), &format!("{at}/division"), &format!("{at}/sync true")), "wanted a division written to a free running {kind} listed under {UNHEARD}, naming sync true as what shows it, got {division}");
        written(&mut app, &format!("{at}/sync"), "true");
        let synced = written(&mut app, &format!("{at}/rateHz"), &FAST_HZ.to_string());
        assert!(names(&unheard(&synced), &format!("{at}/rateHz"), &format!("{at}/sync false")), "wanted rateHz written to a synced {kind} listed under {UNHEARD}, naming sync false as what shows it, got {synced}");
        assert_eq!(read(&mut app, &format!("{at}/rateHz")), FAST_HZ.to_string(), "wanted the rateHz written while synced kept");
        let heard = written(&mut app, &format!("{at}/division"), "\"1/16\"");
        assert!(!names(&unheard(&heard), &format!("{at}/division"), ""), "wanted a division written to a synced {kind} heard, got {heard}");
    }
}

#[test]
fn a_synced_sweep_follows_its_division_and_never_its_rate() {
    for kind in [Kind::ChorusN, Kind::FlangerN, Kind::PhaserN] {
        let slow = played(&swept(kind, true, Division::Quarter, SLOW_HZ));
        assert!(same(&slow, &played(&swept(kind, true, Division::Quarter, FAST_HZ))), "wanted a synced {} to sound the same whatever its rateHz", kind.label());
        assert!(!same(&slow, &played(&swept(kind, true, Division::Sixteenth, SLOW_HZ))), "wanted a synced {} to follow its division", kind.label());
        let free = played(&swept(kind, false, Division::Quarter, SLOW_HZ));
        assert!(same(&free, &played(&swept(kind, false, Division::Sixteenth, SLOW_HZ))), "wanted a free running {} to sound the same whatever its division", kind.label());
        assert!(!same(&free, &played(&swept(kind, false, Division::Quarter, FAST_HZ))), "wanted a free running {} to follow its rateHz", kind.label());
    }
}
