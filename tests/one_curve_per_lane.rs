use bp::app::{App, Event, Opened};
use bp::arp::Arp;
use bp::factory::PRESETS;
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Aim, Clip, Curve, LfoField, Node, Project, Row, TICKS_PER_BEAT};
use std::path::Path;
use support::{CHORD, CORE_ROW, FRAMES_PER_BEAT, LEVEL, call, channels_apart, core, effect, fixed_ids, midi, remembered, song_render};

const TRACK: usize = 0;
const REVERB_ROW: usize = 2;
const DELAY_ROW: usize = 3;
const MASTER_ROW: usize = 0;
const SEND: usize = 0;
const DRAWN_WET: f32 = 0.0;
const HIDDEN_WET: f32 = 1.0;
const DRAWN_TRAVEL: f32 = 0.2;
const HIDDEN_TRAVEL: f32 = 0.8;
const LATE_BEAT: i32 = 2;
const RENDER_BEATS: f64 = 6.0;
const MASTER_FIRST_GAIN: f64 = 0.25;
const SEND_FIRST_GAIN: f64 = 0.5;
const LATER_GAIN: f64 = 1.0;
const SONG: &str = "Doubled Wet.json";
const GROWL: &str = "Instruments/Basses/Growl.json";
const GROWL_UTILITY_ROW: usize = 4;
const DELAY_BAND: &str = "LOOP";
const DELAY_KNOB: &str = "FEEDBACK";
const CORE_BAND: &str = "FILTER";
const CORE_KNOB: &str = "CUTOFF";

fn flat(aim: Aim, travel: f32) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel, bend: 0.0 }] }
}

fn ramp(aim: Aim, from: f32, to: f32) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel: from, bend: 0.0 }, Node { tick: LATE_BEAT * TICKS_PER_BEAT, travel: to, bend: 0.0 }] }
}

fn on_field(curve: Curve, field: LfoField) -> Curve {
    Curve { lfo: Some(field), ..curve }
}

fn wet(travel: f32) -> Curve {
    flat(Aim::Wet(REVERB_ROW), travel)
}

fn rack() -> Vec<Row> {
    vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Reverb), effect(Kind::Delay)]
}

fn song(curves: Vec<Curve>) -> Project {
    let mut project = fixed_ids(Project::new());
    project.tracks.truncate(1);
    project.tracks[TRACK].rack = rack();
    project.tracks[TRACK].clips.push(Clip::chord(0, String::new(), &CHORD));
    project.tracks[TRACK].automation.curves = curves;
    project
}

fn doubled_wet() -> Project {
    song(vec![wet(DRAWN_WET), wet(HIDDEN_WET)])
}

fn written(project: &Project) -> String {
    project.to_json().write()
}

fn read_back(project: &Project) -> Project {
    let text = written(project);
    Project::from_json(&json::parse(&text).expect("wanted the song to parse")).expect("wanted the song to read")
}

fn curves_in_file(project: &Project) -> usize {
    let parsed = json::parse(&written(project)).expect("wanted the song to parse");
    let hosts = parsed.get("tracks").and_then(Json::as_array).into_iter().flatten().chain(parsed.get("returns").and_then(Json::as_array).into_iter().flatten()).chain(parsed.get("master"));
    hosts.map(|host| host.get("curves").and_then(Json::as_array).map_or(0, <[Json]>::len)).sum()
}

fn wet_curves(project: &Project) -> Vec<Curve> {
    project.tracks[TRACK].automation.curves.iter().filter(|curve| curve.aim == Aim::Wet(REVERB_ROW) && curve.lfo.is_none()).cloned().collect()
}

fn resumed(project: &Project) -> App {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", written(project))), "wanted the session to resume");
    app.take_requests();
    app
}

fn render(project: &Project) -> [Vec<f32>; 2] {
    song_render(project, (RENDER_BEATS * FRAMES_PER_BEAT) as usize)
}

fn written_by_agent(app: &mut App, args: &str) -> String {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the agent's write taken: {args}, got {}", reply.text);
    reply.text
}

fn agent_curves(app: &mut App) -> Vec<String> {
    let reply = call(app, "read", &format!(r#"{{"path":"tracks/{TRACK}/curves"}}"#));
    assert!(!reply.failed, "wanted the track's curves read, got {}", reply.text);
    json::parse(&reply.text).and_then(|curves| curves.as_array().map(|curves| curves.iter().map(Json::write).collect())).unwrap_or_else(|| panic!("wanted the curves read as a list, got {}", reply.text))
}

fn reverb_rows(project: &Project) -> Vec<usize> {
    (0..project.tracks[TRACK].rack.len()).filter(|&row| matches!(&project.tracks[TRACK].rack[row], Row::Effect(slot) if slot.params.kind() == Kind::Reverb)).collect()
}

fn curve_json(row: usize, param: &str, value: f64) -> String {
    format!(r#"{{"row":{row},"param":"{param}","nodes":[{{"beat":0,"value":{value}}}]}}"#)
}

fn command(app: &mut App, letter: char) {
    app.event(Event::Key { key: Key::Char(letter), shift: false, command: true, repeat: false });
}

fn stocked(name: &str) -> App {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name).join("Factory");
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in PRESETS.into_iter().filter(|(path, _)| *path == GROWL) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("wanted a preset's folder")).unwrap_or_else(|error| panic!("wanted {}: {error}", file.display()));
        std::fs::write(&file, text).unwrap_or_else(|error| panic!("wanted {} written: {error}", file.display()));
    }
    let mut app = resumed(&song(Vec::new()));
    app.factory(root.to_str().map(String::from).expect("wanted the factory's path as text"));
    app.take_requests();
    app
}

#[test]
fn a_song_file_holding_two_curves_for_one_lane_reads_back_with_only_the_first() {
    let doubled = doubled_wet();
    assert_eq!(curves_in_file(&doubled), 2, "wanted the song file to hold both wet curves, so reading it has a duplicate to drop");
    let read = read_back(&doubled);
    let kept = wet_curves(&read);
    assert_eq!(kept.len(), 1, "wanted one wet curve on the reverb after reading, got {kept:?}");
    assert_eq!(kept[0].at(0.0), f64::from(DRAWN_WET), "wanted the first wet curve, at {DRAWN_WET}, kept, got {kept:?}");
    assert_eq!(read, read_back(&song(vec![wet(DRAWN_WET)])), "wanted the song read back as if it held only its first wet curve");
}

#[test]
fn opening_a_song_file_with_a_doubled_lane_keeps_the_first_curve() {
    let mut app = App::new();
    let opened = app.opened(String::from(SONG), Some(&written(&doubled_wet())), None);
    assert_eq!(opened, Opened::Project, "wanted the song with a doubled wet lane to open, got {opened:?}");
    let kept = wet_curves(&remembered(&mut app));
    assert_eq!(kept, wet_curves(&read_back(&song(vec![wet(DRAWN_WET)]))), "wanted the opened song to hold only the first wet curve, at {DRAWN_WET}, got {kept:?}");
}

#[test]
fn resuming_a_session_with_a_doubled_lane_keeps_the_first_curve() {
    let mut app = resumed(&doubled_wet());
    let seen = agent_curves(&mut app);
    assert_eq!(seen, agent_curves(&mut resumed(&song(vec![wet(DRAWN_WET)]))), "wanted the resumed session to hold only the first wet curve, at {DRAWN_WET}, as an agent reads it");
    assert_eq!(seen.len(), 1, "wanted one curve on the resumed track, got {seen:?}");
}

#[test]
fn the_owners_reverb_plays_its_first_wet_curve_at_zero_not_a_later_one_at_full() {
    let read = read_back(&doubled_wet());
    let (heard, drawn, hidden) = (render(&read), render(&song(vec![wet(DRAWN_WET)])), render(&song(vec![wet(HIDDEN_WET)])));
    assert!(channels_apart(&drawn, &hidden).iter().all(Option::is_some), "wanted the reverb at wet {DRAWN_WET} heard apart from wet {HIDDEN_WET} on both sides, so the test can tell them apart");
    assert_eq!(channels_apart(&heard, &drawn), [None, None], "wanted the loaded song to play the reverb at its first wet curve, {DRAWN_WET}, sample for sample");
    let kept = wet_curves(&read);
    assert!(kept.iter().all(|curve| curve.at(f64::from(LATE_BEAT)) == f64::from(DRAWN_WET)), "wanted the only wet the lane can read to be {DRAWN_WET}, got {kept:?}");
}

#[test]
fn a_ramp_drawn_first_is_heard_over_a_later_flat_copy() {
    let drawn = ramp(Aim::Wet(REVERB_ROW), DRAWN_WET, HIDDEN_WET);
    let read = read_back(&song(vec![drawn.clone(), wet(HIDDEN_WET)]));
    assert_eq!(channels_apart(&render(&read), &render(&song(vec![drawn]))), [None, None], "wanted the loaded song to follow the drawn ramp from {DRAWN_WET} to {HIDDEN_WET}, not the later flat copy at {HIDDEN_WET}");
}

#[test]
fn every_kind_of_lane_keeps_its_first_curve_and_drops_the_later_copy() {
    let aims = [
        ("volume", Aim::Gain),
        ("a send", Aim::Send(SEND)),
        ("the Core's level", Aim::Level(CORE_ROW)),
        ("a Core knob", Aim::knob(CORE_ROW, CORE_BAND, CORE_KNOB)),
        ("the reverb's wet", Aim::Wet(REVERB_ROW)),
        ("a delay knob", Aim::knob(DELAY_ROW, DELAY_BAND, DELAY_KNOB)),
    ];
    for (what, aim) in aims {
        let doubled = song(vec![flat(aim.clone(), DRAWN_TRAVEL), flat(aim.clone(), HIDDEN_TRAVEL)]);
        assert_eq!(curves_in_file(&doubled), 2, "wanted the file to hold both curves on {what}");
        let read = read_back(&doubled);
        let kept: Vec<&Curve> = read.tracks[TRACK].automation.curves.iter().filter(|curve| curve.aim == aim).collect();
        assert_eq!(kept.len(), 1, "wanted one curve on {what} after reading, got {kept:?}");
        assert_eq!(read, read_back(&song(vec![flat(aim.clone(), DRAWN_TRAVEL)])), "wanted {what} read back with only its first curve, at travel {DRAWN_TRAVEL}");
    }
}

#[test]
fn a_return_and_the_master_keep_only_the_first_curve_of_a_lane() {
    let mut doubled = song(Vec::new());
    doubled.master.rack = vec![effect(Kind::Reverb)];
    doubled.master.automation.curves = vec![flat(Aim::Wet(MASTER_ROW), DRAWN_TRAVEL), flat(Aim::Wet(MASTER_ROW), HIDDEN_TRAVEL), flat(Aim::Gain, DRAWN_TRAVEL), flat(Aim::Gain, HIDDEN_TRAVEL)];
    doubled.sends[SEND].automation.curves = vec![flat(Aim::Gain, DRAWN_TRAVEL), flat(Aim::Gain, HIDDEN_TRAVEL)];
    assert_eq!(curves_in_file(&doubled), 6, "wanted the file to hold every doubled curve on the master and return A");
    let mut first = song(Vec::new());
    first.master.rack = vec![effect(Kind::Reverb)];
    first.master.automation.curves = vec![flat(Aim::Wet(MASTER_ROW), DRAWN_TRAVEL), flat(Aim::Gain, DRAWN_TRAVEL)];
    first.sends[SEND].automation.curves = vec![flat(Aim::Gain, DRAWN_TRAVEL)];
    let read = read_back(&doubled);
    assert_eq!((read.master.automation.curves.len(), read.sends[SEND].automation.curves.len()), (2, 1), "wanted the master's wet and volume and return A's volume each down to one curve");
    assert_eq!(read, read_back(&first), "wanted the master and return A read back with only their first curves");
}

#[test]
fn distinct_lanes_on_one_parameter_all_survive_and_only_true_copies_drop() {
    let amount = on_field(wet(DRAWN_TRAVEL), LfoField::Amount);
    let centre = on_field(wet(DRAWN_TRAVEL), LfoField::Center);
    let other_row = flat(Aim::Wet(DELAY_ROW), DRAWN_TRAVEL);
    let other_knob = flat(Aim::knob(DELAY_ROW, DELAY_BAND, DELAY_KNOB), DRAWN_TRAVEL);
    let distinct = vec![amount.clone(), centre.clone(), other_row.clone(), other_knob.clone()];
    let read = read_back(&song(distinct));
    assert_eq!(read.tracks[TRACK].automation.curves.len(), 4, "wanted the reverb wet's LFO amount and centre lanes, the delay's wet lane and its feedback lane all kept, got {:?}", read.tracks[TRACK].automation.curves);
    let doubled = vec![amount, on_field(wet(HIDDEN_TRAVEL), LfoField::Amount), centre, other_row, flat(Aim::Wet(DELAY_ROW), HIDDEN_TRAVEL), other_knob];
    assert_eq!(read_back(&song(doubled)), read, "wanted only the later copies of the LFO amount lane and the delay's wet lane dropped, every first kept");
}

#[test]
fn an_agent_writing_two_curves_for_one_lane_keeps_the_first_and_plays_it() {
    let mut app = resumed(&song(Vec::new()));
    written_by_agent(&mut app, &format!(r#"{{"path":"tracks/{TRACK}/curves","value":[{},{}]}}"#, curve_json(REVERB_ROW, "wet", f64::from(DRAWN_WET)), curve_json(REVERB_ROW, "wet", f64::from(HIDDEN_WET))));
    let landed = remembered(&mut app);
    let kept = wet_curves(&landed);
    assert_eq!(kept, wet_curves(&read_back(&song(vec![wet(DRAWN_WET)]))), "wanted the agent's doubled wet lane to land as its first curve alone, at {DRAWN_WET}, got {kept:?}");
    let listed = agent_curves(&mut app);
    assert_eq!(listed.len(), 1, "wanted the agent to read back one curve, got {listed:?}");
    assert_eq!(channels_apart(&render(&landed), &render(&song(vec![wet(DRAWN_WET)]))), [None, None], "wanted the song the agent wrote to play the reverb at its first wet curve, {DRAWN_WET}");
}

#[test]
fn an_agent_writing_a_whole_track_with_a_doubled_lane_keeps_the_first() {
    let mut app = resumed(&song(Vec::new()));
    let rack = r#"[{"kind":"midi"},{"kind":"core"},{"kind":"reverb"},{"kind":"delay"}]"#;
    let curves = format!("[{},{}]", curve_json(REVERB_ROW, "wet", f64::from(DRAWN_WET)), curve_json(REVERB_ROW, "wet", f64::from(HIDDEN_WET)));
    written_by_agent(&mut app, &format!(r#"{{"path":"tracks/{TRACK}","value":{{"kind":"midi","rack":{rack},"curves":{curves}}}}}"#));
    let kept = wet_curves(&remembered(&mut app));
    assert_eq!(kept, wet_curves(&read_back(&song(vec![wet(DRAWN_WET)]))), "wanted the whole track written with a doubled wet lane to hold its first curve alone, got {kept:?}");
}

#[test]
fn an_agent_writing_a_doubled_lane_on_the_master_and_a_return_keeps_the_first() {
    let gains = |values: &[f64]| format!("[{}]", values.iter().map(|value| format!(r#"{{"param":"gain","nodes":[{{"beat":0,"value":{value}}}]}}"#)).collect::<Vec<String>>().join(","));
    let landed = |master: &[f64], send: &[f64]| {
        let mut app = resumed(&song(Vec::new()));
        written_by_agent(&mut app, &format!(r#"{{"edits":[{{"path":"master/curves","value":{}}},{{"path":"returns/{SEND}/curves","value":{}}}]}}"#, gains(master), gains(send)));
        let project = remembered(&mut app);
        (project.master.automation.curves, project.sends[SEND].automation.curves.clone())
    };
    let (master, send) = landed(&[MASTER_FIRST_GAIN, LATER_GAIN], &[SEND_FIRST_GAIN, LATER_GAIN]);
    assert_eq!((master.len(), send.len()), (1, 1), "wanted the master's and return A's doubled volume lanes each down to one curve, got {master:?} and {send:?}");
    assert_eq!((master, send), landed(&[MASTER_FIRST_GAIN], &[SEND_FIRST_GAIN]), "wanted the first volume curves, {MASTER_FIRST_GAIN} on the master and {SEND_FIRST_GAIN} on return A, kept as if written alone");
}

#[test]
fn a_preset_written_with_a_doubled_lane_beside_it_keeps_the_first() {
    let mut app = stocked("one_curve_per_lane_preset");
    let curves = format!("[{},{}]", curve_json(GROWL_UTILITY_ROW, "wet", f64::from(DRAWN_TRAVEL)), curve_json(GROWL_UTILITY_ROW, "wet", f64::from(HIDDEN_TRAVEL)));
    written_by_agent(&mut app, &format!(r#"{{"path":"tracks/{TRACK}","value":{{"preset":"{GROWL}","curves":{curves}}}}}"#));
    let landed = remembered(&mut app);
    let rack = &landed.tracks[TRACK].rack;
    let utility = rack.iter().position(|row| matches!(row, Row::Effect(slot) if slot.params.kind() == Kind::Utility)).unwrap_or_else(|| panic!("wanted {GROWL}'s utility landed on the track, got {rack:?}"));
    let kept: Vec<(usize, f64)> = landed.tracks[TRACK].automation.curves.iter().filter(|curve| matches!(curve.aim, Aim::Wet(_)) && curve.lfo.is_none()).map(|curve| (curve.aim.row_or_top(), curve.at(0.0))).collect();
    assert_eq!(kept.len(), 1, "wanted the preset's utility to keep one wet curve, got {kept:?}");
    assert_eq!(kept[0].0, utility, "wanted the wet curve on the utility the preset landed, row {utility}, got {kept:?}");
    assert!((kept[0].1 - f64::from(DRAWN_TRAVEL)).abs() < 1e-6, "wanted the first wet curve, at {DRAWN_TRAVEL}, kept beside the preset, got {kept:?}");
}

#[test]
fn pasted_rows_carry_one_curve_per_lane_the_first() {
    let mut app = resumed(&doubled_wet());
    command(&mut app, 'a');
    command(&mut app, 'c');
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    let reverbs = reverb_rows(&pasted);
    assert_eq!(reverbs.len(), 2, "wanted the reverb pasted beside the original, got rack {:?}", pasted.tracks[TRACK].rack);
    for row in reverbs {
        let held: Vec<f64> = pasted.tracks[TRACK].automation.curves.iter().filter(|curve| curve.aim == Aim::Wet(row) && curve.lfo.is_none()).map(|curve| curve.at(0.0)).collect();
        assert_eq!(held, vec![f64::from(DRAWN_WET)], "wanted the reverb at row {row} to hold one wet curve, the first at {DRAWN_WET}, got {held:?}");
    }
}

#[test]
fn rows_pasted_into_another_song_carry_one_curve_per_lane_the_first() {
    let mut app = resumed(&doubled_wet());
    command(&mut app, 'a');
    command(&mut app, 'c');
    let mut other = song(Vec::new());
    other.tracks[TRACK].rack = vec![midi(Arp::DEFAULT), core(LEVEL)];
    let opened = app.opened(String::from(SONG), Some(&written(&other)), None);
    assert_eq!(opened, Opened::Project, "wanted the second song to open, got {opened:?}");
    command(&mut app, 'a');
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    let wets: Vec<(usize, f64)> = pasted.tracks[TRACK].automation.curves.iter().filter(|curve| matches!(curve.aim, Aim::Wet(_)) && curve.lfo.is_none()).map(|curve| (curve.aim.row_or_top(), curve.at(0.0))).collect();
    assert_eq!(wets.len(), 1, "wanted the pasted reverb alone to bring one wet curve into the other song, got {wets:?}");
    assert_eq!(reverb_rows(&pasted), vec![wets[0].0], "wanted the pasted wet curve on the pasted reverb, got rack {:?}", pasted.tracks[TRACK].rack);
    assert_eq!(wets[0].1, f64::from(DRAWN_WET), "wanted the pasted wet curve to be the first, at {DRAWN_WET}");
}
