use bp::app::{App, Event, Opened};
use bp::arp::Arp;
use bp::factory::PRESETS;
use bp::fx::Kind;
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Aim, Clip, Curve, LaneLfo, LfoField, LfoShape, Node, Preset, Project, Row, moved_lfos};
use std::path::Path;
use support::{CHORD, CORE_ROW, FRAMES_PER_BEAT, HEIGHT, LEVEL, WIDTH, call, channels_apart, core, effect, midi, remembered, song_render};

const TRACK: usize = 0;
const DELAY_ROW: usize = 2;
const SEND: usize = 0;
const OSC_LEVEL: (&str, &str) = ("OSC 1", "LEVEL");
const WET_PAN: &str = "wetPan";
const FEEDBACK: &str = "feedback";
const FIRST_AMOUNT: f64 = 0.8;
const LATER_AMOUNT: f64 = 0.4;
const LATER_PHASE: f64 = 0.5;
const LATER_CENTRE: f64 = 0.9;
const LATER_HZ: f64 = 3.0;
const PLAIN_TRAVEL: f32 = 0.9;
const FIELD_TRAVEL: f32 = 0.6;
const RENDER_BEATS: f64 = 4.0;
const SAMPLE_UNTIL: i32 = 4;
const CLOSE: f64 = 1e-6;
const SONG: &str = "Doubled Wave.json";
const DOUBLED_PRESET: &str = "Doubled Pan.json";
const CROSS: &str = "Effects/Delay/Cross.json";
const DOUBLED_DELAY: &str = r#"{"kind":"delay","lfos":[{"row":0,"param":"wetPan","amount":0.6,"tempoSync":true,"division":"1/4"},{"row":0,"param":"wetPan","amount":0.2,"tempoSync":true,"division":"1/2"}]}"#;
const DOUBLED_DELAY_FIRST: f64 = 0.6;

fn osc_level() -> Aim {
    Aim::knob(CORE_ROW, OSC_LEVEL.0, OSC_LEVEL.1)
}

fn first_wave(aim: Aim) -> LaneLfo {
    LaneLfo { amount: FIRST_AMOUNT, ..LaneLfo::blank(aim) }
}

fn later_wave(aim: Aim) -> LaneLfo {
    LaneLfo { amount: LATER_AMOUNT, shape: LfoShape::Square, phase: LATER_PHASE, centre: LATER_CENTRE, sync: false, rate_hz: LATER_HZ, ..LaneLfo::blank(aim) }
}

fn flat(aim: Aim, travel: f32) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel, bend: 0.0 }] }
}

fn keyed(row: usize, entry: &Row, path: &str) -> Aim {
    let knob = entry.knobs().iter().find(|knob| knob.path == path).unwrap_or_else(|| panic!("wanted {path} on the {} row", entry.label()));
    Aim::knob(row, knob.band, knob.name)
}

fn delay_aim(path: &str) -> Aim {
    keyed(DELAY_ROW, &effect(Kind::Delay), path)
}

fn osc_level_path() -> String {
    core(LEVEL).knobs().iter().find(|knob| (knob.band, knob.name) == OSC_LEVEL).map(|knob| knob.path.clone()).expect("wanted the Core's OSC 1 level to be a lane key")
}

fn song(lfos: Vec<LaneLfo>, curves: Vec<Curve>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[TRACK].rack = vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Delay)];
    project.tracks[TRACK].clips.push(Clip::chord(0, String::new(), &CHORD));
    project.tracks[TRACK].automation.lfos = lfos;
    project.tracks[TRACK].automation.curves = curves;
    project
}

fn doubled() -> Project {
    song(vec![first_wave(osc_level()), later_wave(osc_level())], Vec::new())
}

fn first_only() -> Project {
    song(vec![first_wave(osc_level())], Vec::new())
}

fn later_only() -> Project {
    song(vec![later_wave(osc_level())], Vec::new())
}

fn written(project: &Project) -> String {
    project.to_json().write()
}

fn read_back(project: &Project) -> Project {
    Project::from_json(&json::parse(&written(project)).expect("wanted the song to parse")).expect("wanted the song to read")
}

fn track_json(project: &Project, key: &str) -> Json {
    let parsed = json::parse(&written(project)).expect("wanted the song to parse");
    parsed.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.first()).and_then(|track| track.get(key)).cloned().unwrap_or(Json::Array(Vec::new()))
}

fn listed(json: &Json) -> usize {
    json.as_array().map_or(0, <[Json]>::len)
}

fn waves_on(project: &Project, aim: &Aim) -> Vec<LaneLfo> {
    project.tracks[TRACK].automation.lfos.iter().filter(|lfo| lfo.aim == *aim).cloned().collect()
}

fn plain_curves_on(project: &Project, aim: &Aim) -> Vec<Curve> {
    project.tracks[TRACK].automation.curves.iter().filter(|curve| curve.aim == *aim && curve.lfo.is_none()).cloned().collect()
}

fn render(project: &Project) -> [Vec<f32>; 2] {
    song_render(project, (RENDER_BEATS * FRAMES_PER_BEAT) as usize)
}

fn resumed(project: &Project, open: usize) -> App {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"palette\":false,\"keyboard\":false,\"selected\":{TRACK},\"open\":{open}}}", written(project))), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn agent_wrote(app: &mut App, args: &str) -> String {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the agent's write taken: {args}, got {}", reply.text);
    reply.text
}

fn agent_read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn sampled(project: &Project) -> Vec<(f64, f64)> {
    let mut app = resumed(project, CORE_ROW);
    let path = format!("tracks/{TRACK}/rack/{CORE_ROW}/{}", osc_level_path());
    let reply = call(&mut app, "read", &format!(r#"{{"path":"{path}","fromBeat":0,"untilBeat":{SAMPLE_UNTIL}}}"#));
    assert!(!reply.failed, "wanted {path} sampled, got {}", reply.text);
    let read = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} sampled as JSON, got {}", reply.text));
    let pairs = read.get("samples").and_then(Json::as_array).unwrap_or_else(|| panic!("wanted samples for {path}, got {}", reply.text));
    pairs.iter().filter_map(|pair| Some((pair.as_array()?.first()?.as_f64()?, pair.as_array()?.get(1)?.as_f64()?))).collect()
}

fn command(app: &mut App, letter: char) {
    app.event(Event::Key { key: Key::Char(letter), shift: false, command: true, repeat: false });
}

fn preset_text(path: &str) -> &'static str {
    PRESETS.iter().find(|(known, _)| *known == path).map(|(_, text)| *text).unwrap_or_else(|| panic!("wanted {path} in the factory"))
}

fn cross_lane(aim: &Aim) -> LaneLfo {
    let Some(Preset::Row(_, _, lfos)) = Preset::from_json(&json::parse(preset_text(CROSS)).expect("wanted Cross to parse")) else {
        panic!("wanted {CROSS} to read as a row preset");
    };
    moved_lfos(lfos, |_| Some(DELAY_ROW)).into_iter().find(|lfo| lfo.aim == *aim).unwrap_or_else(|| panic!("wanted {CROSS} to bring a wave on {aim:?}"))
}

fn stocked(name: &str, project: &Project) -> App {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name).join("Factory");
    let _ = std::fs::remove_dir_all(&root);
    let file = root.join(CROSS);
    std::fs::create_dir_all(file.parent().expect("wanted a preset's folder")).unwrap_or_else(|error| panic!("wanted {}: {error}", file.display()));
    std::fs::write(&file, preset_text(CROSS)).unwrap_or_else(|error| panic!("wanted {} written: {error}", file.display()));
    let mut app = resumed(project, CORE_ROW);
    app.factory(root.to_str().map(String::from).expect("wanted the factory's path as text"));
    app.take_requests();
    app
}

fn curved_delay() -> Project {
    song(Vec::new(), vec![flat(delay_aim(WET_PAN), PLAIN_TRAVEL), flat(delay_aim(FEEDBACK), PLAIN_TRAVEL)])
}

#[test]
fn a_song_holding_two_lfos_on_one_knob_reads_back_with_only_the_first() {
    assert_eq!(listed(&track_json(&doubled(), "lfos")), 2, "wanted the song file to hold both waves on the Core's OSC 1 level, so reading it has one to drop");
    let read = read_back(&doubled());
    let kept = waves_on(&read, &osc_level());
    assert_eq!(kept.len(), 1, "wanted one wave on the Core's OSC 1 level after reading, got {kept:?}");
    assert_eq!(kept[0].amount, FIRST_AMOUNT, "wanted the first wave, at amount {FIRST_AMOUNT}, kept, got {kept:?}");
    assert_eq!(read, read_back(&first_only()), "wanted the song read back as if it held only its first wave");
}

#[test]
fn a_doubled_lfo_plays_as_the_first_alone_never_as_a_sum() {
    let (heard, first, later, still) = (render(&read_back(&doubled())), render(&first_only()), render(&later_only()), render(&song(Vec::new(), Vec::new())));
    assert!(channels_apart(&first, &still).iter().all(Option::is_some), "wanted the first wave heard on the Core's OSC 1 level, the song apart from the song without it");
    assert!(channels_apart(&first, &later).iter().all(Option::is_some), "wanted the two waves to sound apart, so the test can tell which plays");
    assert_eq!(channels_apart(&heard, &first), [None, None], "wanted the song with two waves on one knob to play the first alone, sample for sample, nothing summed");
}

#[test]
fn the_engine_plays_one_wave_per_knob_even_when_handed_two() {
    assert_eq!(channels_apart(&render(&doubled()), &render(&first_only())), [None, None], "wanted the engine, handed two waves on one knob, to play the first alone, sample for sample, never their sum");
}

#[test]
fn opening_a_song_with_two_lfos_on_one_knob_keeps_the_first() {
    let mut app = App::new();
    let opened = app.opened(String::from(SONG), Some(&written(&doubled())), None);
    assert_eq!(opened, Opened::Project, "wanted the song with a doubled wave to open, got {opened:?}");
    assert_eq!(waves_on(&remembered(&mut app), &osc_level()), waves_on(&read_back(&first_only()), &osc_level()), "wanted the opened song to hold only the first wave on the Core's OSC 1 level");
}

#[test]
fn resuming_a_session_with_two_lfos_on_one_knob_keeps_the_first() {
    let mut app = resumed(&doubled(), CORE_ROW);
    let lanes = agent_read(&mut app, &format!("tracks/{TRACK}/lfos"));
    assert_eq!(listed(&lanes), 1, "wanted one wave on the resumed track as an agent reads it, got {}", lanes.write());
    assert_eq!(lanes, agent_read(&mut resumed(&first_only(), CORE_ROW), &format!("tracks/{TRACK}/lfos")), "wanted the resumed wave to be the first");
}

#[test]
fn an_agent_samples_the_knob_as_the_first_wave_alone() {
    let (heard, first, later) = (sampled(&doubled()), sampled(&first_only()), sampled(&later_only()));
    assert_ne!(first, later, "wanted the two waves sampled apart, so the test can tell which the agent reads");
    assert_eq!(heard, first, "wanted the Core's OSC 1 level sampled as the first wave alone, beat for beat");
}

#[test]
fn an_agent_writing_two_lfos_on_one_knob_keeps_the_first() {
    let mut app = resumed(&song(Vec::new(), Vec::new()), CORE_ROW);
    agent_wrote(&mut app, &format!(r#"{{"path":"tracks/{TRACK}/lfos","value":{}}}"#, track_json(&doubled(), "lfos").write()));
    let kept = waves_on(&remembered(&mut app), &osc_level());
    assert_eq!(kept, waves_on(&read_back(&first_only()), &osc_level()), "wanted the agent's two waves on one knob to land as the first alone, got {kept:?}");
}

#[test]
fn a_return_and_the_master_keep_one_lfo_per_knob() {
    let mut project = song(Vec::new(), Vec::new());
    project.master.automation.lfos = vec![first_wave(Aim::Gain), later_wave(Aim::Gain)];
    project.sends[SEND].automation.lfos = vec![first_wave(Aim::Gain), later_wave(Aim::Gain)];
    let read = read_back(&project);
    let amounts = |lfos: &[LaneLfo]| lfos.iter().map(|lfo| lfo.amount).collect::<Vec<f64>>();
    assert_eq!((amounts(&read.master.automation.lfos), amounts(&read.sends[SEND].automation.lfos)), (vec![FIRST_AMOUNT], vec![FIRST_AMOUNT]), "wanted the master's and return A's volume each down to the first wave");
}

#[test]
fn a_preset_file_with_two_lfos_on_one_knob_lands_with_the_first() {
    let mut app = resumed(&song(Vec::new(), Vec::new()), CORE_ROW);
    agent_wrote(&mut app, &format!(r#"{{"path":"tracks/{TRACK}/rack","value":[{{"kind":"midi"}},{{"kind":"core"}}]}}"#));
    let opened = app.opened(String::from(DOUBLED_PRESET), Some(DOUBLED_DELAY), None);
    assert_eq!(opened, Opened::Preset, "wanted the delay preset to land, got {opened:?}");
    let landed = remembered(&mut app);
    let row = landed.tracks[TRACK].rack.iter().position(|entry| entry.label() == Kind::Delay.label()).unwrap_or_else(|| panic!("wanted the delay landed, got {:?}", landed.tracks[TRACK].rack));
    let kept: Vec<f64> = waves_on(&landed, &keyed(row, &effect(Kind::Delay), WET_PAN)).iter().map(|lfo| lfo.amount).collect();
    assert_eq!(kept, vec![DOUBLED_DELAY_FIRST], "wanted the preset's first wet pan wave alone on the landed delay");
}

#[test]
fn pasted_rows_bring_one_lfo_per_knob_the_first() {
    let mut app = resumed(&doubled(), CORE_ROW);
    command(&mut app, 'a');
    command(&mut app, 'c');
    command(&mut app, 'v');
    let pasted = remembered(&mut app);
    let cores: Vec<usize> = (0..pasted.tracks[TRACK].rack.len()).filter(|&row| pasted.tracks[TRACK].rack[row].is_core()).collect();
    assert_eq!(cores.len(), 2, "wanted the Core pasted beside the original, got {:?}", pasted.tracks[TRACK].rack);
    for row in cores {
        let amounts: Vec<f64> = waves_on(&pasted, &Aim::knob(row, OSC_LEVEL.0, OSC_LEVEL.1)).iter().map(|lfo| lfo.amount).collect();
        assert_eq!(amounts, vec![FIRST_AMOUNT], "wanted the Core at row {row} to hold one wave on its OSC 1 level, the first");
    }
}

#[test]
fn a_shown_wave_replaces_the_plain_curve_on_its_knob_when_a_song_is_read() {
    let both = song(vec![first_wave(osc_level())], vec![flat(osc_level(), PLAIN_TRAVEL), flat(delay_aim(FEEDBACK), PLAIN_TRAVEL)]);
    assert_eq!(listed(&track_json(&both, "curves")), 2, "wanted the file to hold the plain curve under the wave");
    let read = read_back(&both);
    assert_eq!(plain_curves_on(&read, &osc_level()), Vec::new(), "wanted the plain curve on the Core's OSC 1 level dropped under its wave");
    assert_eq!(waves_on(&read, &osc_level()).len(), 1, "wanted the wave kept");
    assert_eq!(plain_curves_on(&read, &delay_aim(FEEDBACK)).len(), 1, "wanted the delay feedback curve, under no wave, kept");
    let waved = song(vec![first_wave(osc_level())], vec![flat(delay_aim(FEEDBACK), PLAIN_TRAVEL)]);
    assert_eq!(channels_apart(&render(&read), &render(&waved)), [None, None], "wanted the read song to play the wave alone on the Core's OSC 1 level, the curve under it unheard");
}

#[test]
fn a_resting_lfo_at_no_amount_leaves_the_plain_curve_in_charge() {
    let resting = LaneLfo { amount: 0.0, ..first_wave(osc_level()) };
    let read = read_back(&song(vec![resting], vec![flat(osc_level(), PLAIN_TRAVEL)]));
    assert_eq!(plain_curves_on(&read, &osc_level()).len(), 1, "wanted a plain curve under an LFO at amount 0, no wave shown, kept");
}

#[test]
fn an_lfo_field_curve_alone_makes_a_wave_that_replaces_the_plain_curve() {
    let field = Curve { lfo: Some(LfoField::Amount), ..flat(osc_level(), FIELD_TRAVEL) };
    let read = read_back(&song(Vec::new(), vec![flat(osc_level(), PLAIN_TRAVEL), field.clone()]));
    let curves = &read.tracks[TRACK].automation.curves;
    assert_eq!(plain_curves_on(&read, &osc_level()), Vec::new(), "wanted the plain curve dropped under the wave its LFO amount lane shows, got {curves:?}");
    assert_eq!(curves.iter().filter(|curve| curve.lfo == Some(LfoField::Amount)).count(), 1, "wanted the LFO amount lane kept, got {curves:?}");
}

#[test]
fn an_agent_writing_an_lfo_and_a_curve_on_one_knob_keeps_the_lfo() {
    let both = song(vec![first_wave(osc_level())], vec![flat(osc_level(), PLAIN_TRAVEL)]);
    let mut app = resumed(&song(Vec::new(), Vec::new()), CORE_ROW);
    agent_wrote(&mut app, &format!(r#"{{"edits":[{{"path":"tracks/{TRACK}/curves","value":{}}},{{"path":"tracks/{TRACK}/lfos","value":{}}}]}}"#, track_json(&both, "curves").write(), track_json(&both, "lfos").write()));
    let landed = remembered(&mut app);
    assert_eq!((plain_curves_on(&landed, &osc_level()).len(), waves_on(&landed, &osc_level()).len()), (0, 1), "wanted the agent's wave kept and its plain curve on the same knob dropped");
}

#[test]
fn an_agent_writing_a_wave_and_a_curve_on_a_returns_volume_keeps_the_wave() {
    let mut app = resumed(&song(Vec::new(), Vec::new()), CORE_ROW);
    agent_wrote(&mut app, &format!(r#"{{"edits":[{{"path":"returns/{SEND}/curves","value":[{{"param":"gain","nodes":[{{"beat":0,"value":0.5}}]}}]}},{{"path":"returns/{SEND}/lfos","value":[{{"param":"gain","amount":{FIRST_AMOUNT}}}]}}]}}"#));
    let lanes = &remembered(&mut app).sends[SEND].automation;
    assert_eq!((lanes.curves.len(), lanes.lfos.len()), (0, 1), "wanted return A's volume wave kept and the plain curve under it dropped, got {lanes:?}");
}

#[test]
fn a_row_preset_an_agent_loads_brings_waves_that_replace_the_curves_on_their_knobs() {
    let mut app = stocked("one_lfo_per_knob_cross", &curved_delay());
    agent_wrote(&mut app, &format!(r#"{{"path":"tracks/{TRACK}/rack/{DELAY_ROW}/preset","value":"{CROSS}"}}"#));
    let landed = remembered(&mut app);
    assert_eq!(plain_curves_on(&landed, &delay_aim(WET_PAN)), Vec::new(), "wanted the wet pan curve dropped under the wave {CROSS} brings");
    let waves = waves_on(&landed, &delay_aim(WET_PAN));
    assert!(waves.len() == 1 && (waves[0].amount - cross_lane(&delay_aim(WET_PAN)).amount).abs() < CLOSE, "wanted {CROSS}'s one wet pan wave alone on the delay, got {waves:?}");
    assert_eq!(plain_curves_on(&landed, &delay_aim(FEEDBACK)).len(), 1, "wanted the feedback curve, under no wave, kept");
}

#[test]
fn opening_a_row_preset_onto_the_open_row_brings_waves_that_replace_the_curves_on_their_knobs() {
    let mut app = resumed(&curved_delay(), DELAY_ROW);
    let opened = app.opened(String::from(CROSS), Some(preset_text(CROSS)), None);
    assert_eq!(opened, Opened::Preset, "wanted {CROSS} to land on the open delay, got {opened:?}");
    let landed = remembered(&mut app);
    assert_eq!(landed.tracks[TRACK].rack.len(), 3, "wanted {CROSS} to take the open delay's place, not add a row, got {:?}", landed.tracks[TRACK].rack);
    assert_eq!(plain_curves_on(&landed, &delay_aim(WET_PAN)), Vec::new(), "wanted the wet pan curve dropped under the wave {CROSS} brings");
    let waves = waves_on(&landed, &delay_aim(WET_PAN));
    assert!(waves.len() == 1 && (waves[0].amount - cross_lane(&delay_aim(WET_PAN)).amount).abs() < CLOSE, "wanted {CROSS}'s one wet pan wave on the delay, got {waves:?}");
    assert_eq!(plain_curves_on(&landed, &delay_aim(FEEDBACK)).len(), 1, "wanted the feedback curve, under no wave, kept");
}
