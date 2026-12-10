use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::{Fill, Rect, Tone};
use bp::face::{DOT, DOT_INSET};
use bp::fx::Kind;
use bp::json::Json;
use bp::project::{Aim, Curve, Host, LaneLfo, Node, Project, SEND_COUNT, TICKS_PER_BEAT, Track};
use support::{CORE_ROW, LEVEL, WIDTH, call, core, effect, midi};

const TALL: i32 = 1200;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const MASTER_DOT_INSET: i32 = DOT_INSET + 1;
const VOL_W: i32 = 28;
const CELL_H: i32 = 28;
const SENDS_SHOWN: i32 = 4;
const MASTER_W: i32 = SENDS_SHOWN * (CELL_H + BORDER) + BORDER;
const SEND_CELL: i32 = CELL_H + 2 * BORDER;
const CYCLE_H: i32 = CELL_H + 2 * BORDER;
const UTILITY_ROW: usize = CORE_ROW + 1;
const DELAY_ROW: usize = CORE_ROW + 2;
const GROUP: usize = 0;
const KICK: usize = 1;
const SNARE: usize = 2;
const BASS: usize = 3;
const FOLDED_BASS_SLOT: usize = 1;
const SEND_A: usize = 0;
const SEND_B: usize = 1;
const LOW: f32 = 0.2;
const HIGH: f32 = 0.8;
const SPAN_BEATS: i32 = 4;
const SWING: f64 = 0.5;
const STILL: f64 = 0.0;

fn curve(aim: Aim) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel: LOW, bend: 0.0 }, Node { tick: SPAN_BEATS * TICKS_PER_BEAT, travel: HIGH, bend: 0.0 }] }
}

fn lfo(aim: Aim, amount: f64) -> LaneLfo {
    LaneLfo { amount, ..LaneLfo::blank(aim) }
}

fn plain() -> Track {
    Track { rack: vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Utility), effect(Kind::Delay)], ..Track::blank() }
}

fn curved(aim: Aim) -> Track {
    let mut track = plain();
    track.automation.curves.push(curve(aim));
    track
}

fn waved(aim: Aim, amount: f64) -> Track {
    let mut track = plain();
    track.automation.lfos.push(lfo(aim, amount));
    track
}

fn song(tracks: Vec<(Track, bool)>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, (track, inside)) in tracks.into_iter().enumerate() {
        project.add_track_outside(at, track);
        project.tracks[at].inside = inside;
    }
    project
}

fn alone(track: Track) -> Project {
    song(vec![(track, false)])
}

fn drums(group: Track, kick: Track, snare: Track, bass: Track, folded: bool) -> Project {
    let mut project = song(vec![(Track { group: true, rack: Vec::new(), ..group }, false), (kick, true), (snare, true), (bass, false)]);
    project.tracks[GROUP].folded = folded;
    project
}

fn hosts(project: &Project) -> Vec<Host> {
    (0..project.tracks.len()).map(Host::Track).chain((0..SEND_COUNT).map(Host::Send)).chain([Host::Master]).collect()
}

fn opened(project: &Project) -> App {
    let back = Project::from_json(&project.to_json()).expect("wanted the song to read back");
    for host in hosts(project) {
        assert_eq!(back.automation(host).automates(), project.automation(host).automates(), "wanted {host:?}'s automation to survive the song file, so the dot is tested on what the app opens");
    }
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", project.to_json().write());
    let mut app = App::new();
    app.resume(&session);
    app.draw(WIDTH, TALL);
    app.take_requests();
    app
}

fn painted(app: &mut App) -> Vec<Fill> {
    app.draw(WIDTH, TALL).to_vec()
}

fn dots(fills: &[Fill]) -> Vec<(i32, i32)> {
    let haloed = |x: i32, y: i32| fills.iter().any(|fill| fill.tone == Tone::Ground && fill.rect == Rect::new(x - 1, y - 1, DOT + 2, DOT + 2));
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == DOT && fill.rect.h == DOT && haloed(fill.rect.x, fill.rect.y)).map(|fill| (fill.rect.x, fill.rect.y)).collect()
}

fn tile_top(slot: usize) -> i32 {
    RAIL + slot as i32 * (TILE - BORDER)
}

fn fader_dot(slot: usize) -> (i32, i32) {
    (TILE + VOL_W - DOT_INSET - DOT, tile_top(slot) + BORDER + DOT_INSET)
}

fn lit(app: &mut App, slot: usize) -> bool {
    dots(&painted(app)).contains(&fader_dot(slot))
}

fn master_dot_x() -> i32 {
    WIDTH - BORDER - MASTER_DOT_INSET - DOT
}

fn panel_lit(app: &mut App) -> bool {
    dots(&painted(app)).iter().any(|&(x, _)| x == master_dot_x())
}

fn header_dots(app: &mut App, slot: usize) -> Vec<(i32, i32)> {
    let (top, bottom) = (tile_top(slot), tile_top(slot) + TILE);
    dots(&painted(app)).into_iter().filter(|&(x, y)| x < TILE && (top..bottom).contains(&y)).collect()
}

fn show_return(app: &mut App, send: usize) {
    let (x, y) = (WIDTH - MASTER_W + send as i32 * (CELL_H + BORDER) + SEND_CELL / 2, TALL - CYCLE_H - (CELL_H + BORDER) + SEND_CELL / 2);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
    app.draw(WIDTH, TALL);
}

fn lights_alone(track: Track, what: &str) {
    let mut app = opened(&alone(track));
    assert!(lit(&mut app, 0), "wanted {what} to light the fader's top-right dot at {:?}, found dots at {:?}", fader_dot(0), dots(&painted(&mut app)));
}

#[test]
fn a_track_without_automation_shows_no_fader_dot() {
    let mut app = opened(&alone(plain()));
    let found = dots(&painted(&mut app));
    assert!(!found.contains(&fader_dot(0)), "wanted no dot on a plain track's fader, found dots at {found:?}");
}

#[test]
fn a_volume_curve_lights_the_fader_dot() {
    lights_alone(curved(Aim::Gain), "a volume curve");
}

#[test]
fn a_pan_curve_lights_the_fader_dot() {
    lights_alone(curved(Aim::knob(UTILITY_ROW, "STRIP", "PAN")), "a pan curve on the track's Utility");
}

#[test]
fn a_send_curve_lights_the_fader_dot() {
    for send in [SEND_A, SEND_B] {
        lights_alone(curved(Aim::Send(send)), &format!("a curve on send {send}"));
    }
}

#[test]
fn a_device_knob_curve_lights_the_fader_dot() {
    lights_alone(curved(Aim::knob(DELAY_ROW, "TIME", "DRY")), "a curve on the Delay's dry knob");
}

#[test]
fn a_synth_knob_curve_lights_the_fader_dot() {
    lights_alone(curved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF")), "a curve on the Core's filter cutoff");
}

#[test]
fn a_mix_curve_lights_the_fader_dot() {
    lights_alone(curved(Aim::Level(CORE_ROW)), "a curve on the Core's level");
    lights_alone(curved(Aim::Wet(DELAY_ROW)), "a curve on the Delay's wet");
}

#[test]
fn a_running_lfo_lights_the_fader_dot() {
    lights_alone(waved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"), SWING), "an LFO swinging the cutoff");
    lights_alone(waved(Aim::Gain, SWING), "an LFO swinging the volume");
}

#[test]
fn an_lfo_at_no_amount_leaves_the_fader_dot_dark() {
    let mut app = opened(&alone(waved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"), STILL)));
    assert!(!lit(&mut app, 0), "wanted an LFO at amount 0 to count as no automation, but the fader dot is lit");
}

#[test]
fn only_the_automated_track_lights_its_dot() {
    let mut app = opened(&song(vec![(plain(), false), (curved(Aim::knob(DELAY_ROW, "TIME", "DRY")), false), (plain(), false)]));
    let shown = [lit(&mut app, 0), lit(&mut app, 1), lit(&mut app, 2)];
    assert_eq!(shown, [false, true, false], "wanted only the second track's fader dot lit, its Delay carrying a curve");
}

#[test]
fn a_group_lights_its_dot_for_a_members_volume_curve_open_and_folded() {
    for folded in [false, true] {
        let mut app = opened(&drums(Track::group(), plain(), curved(Aim::Gain), plain(), folded));
        assert!(lit(&mut app, GROUP), "wanted the group's fader dot lit by its snare's volume curve, folded {folded}");
    }
}

#[test]
fn a_group_lights_its_dot_for_any_automation_on_a_member_open_and_folded() {
    let members = [
        ("a pan curve", curved(Aim::knob(UTILITY_ROW, "STRIP", "PAN"))),
        ("a send curve", curved(Aim::Send(SEND_A))),
        ("a device knob curve", curved(Aim::knob(DELAY_ROW, "TIME", "DRY"))),
        ("a synth knob curve", curved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"))),
        ("a running LFO", waved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"), SWING)),
    ];
    for (what, kick) in members {
        for folded in [false, true] {
            let mut app = opened(&drums(Track::group(), kick.clone(), plain(), plain(), folded));
            assert!(lit(&mut app, GROUP), "wanted the group's fader dot lit by {what} on its kick, folded {folded}");
        }
    }
}

#[test]
fn a_group_lights_its_dot_for_its_own_automation() {
    let own = [("a volume curve", curve(Aim::Gain)), ("a send curve", curve(Aim::Send(SEND_A)))];
    for (what, lane) in own {
        for folded in [false, true] {
            let mut group = Track::group();
            group.automation.curves.push(lane.clone());
            let mut app = opened(&drums(group, plain(), plain(), plain(), folded));
            assert!(lit(&mut app, GROUP), "wanted the group's fader dot lit by {what} of its own, folded {folded}");
        }
    }
    let mut group = Track::group();
    group.automation.lfos.push(lfo(Aim::Gain, SWING));
    let mut app = opened(&drums(group, plain(), plain(), plain(), true));
    assert!(lit(&mut app, GROUP), "wanted the group's fader dot lit by a running LFO on its own volume");
}

#[test]
fn a_group_keeps_its_dot_dark_while_only_a_track_outside_it_is_automated() {
    for folded in [false, true] {
        let mut app = opened(&drums(Track::group(), plain(), plain(), curved(Aim::Gain), folded));
        assert!(!lit(&mut app, GROUP), "wanted the group's dot dark with only the bass outside it automated, folded {folded}");
        let bass_slot = if folded { FOLDED_BASS_SLOT } else { BASS };
        assert!(lit(&mut app, bass_slot), "wanted the bass's own fader dot lit by its volume curve, folded {folded}");
    }
}

#[test]
fn a_group_with_nothing_automated_keeps_its_dot_dark() {
    for folded in [false, true] {
        let mut app = opened(&drums(Track::group(), plain(), waved(Aim::Gain, STILL), plain(), folded));
        assert!(!lit(&mut app, GROUP), "wanted the group's dot dark with no automation in it, an LFO at amount 0 included, folded {folded}");
    }
}

#[test]
fn an_open_group_lights_the_automated_members_own_dot_and_not_the_plain_ones() {
    let mut app = opened(&drums(Track::group(), plain(), curved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF")), plain(), false));
    let shown = [lit(&mut app, GROUP), lit(&mut app, KICK), lit(&mut app, SNARE), lit(&mut app, BASS)];
    assert_eq!(shown, [true, false, true, false], "wanted the group and its automated snare lit, the plain kick and the bass outside dark");
}

#[test]
fn a_group_header_has_no_top_left_dot() {
    for folded in [false, true] {
        let mut app = opened(&drums(Track::group(), curved(Aim::Gain), curved(Aim::Gain), plain(), folded));
        let marks = header_dots(&mut app, GROUP);
        assert!(marks.is_empty(), "wanted no dot in the group header's corner with every member's volume automated, folded {folded}, found {marks:?}");
        assert!(lit(&mut app, GROUP), "wanted the members' automation marked on the group's fader dot instead, folded {folded}");
    }
}

#[test]
fn the_master_dot_lights_for_any_automation_on_the_master() {
    let mut quiet = alone(plain());
    quiet.master.rack = vec![effect(Kind::Utility)];
    let mut app = opened(&quiet);
    assert!(!panel_lit(&mut app), "wanted the master fader's dot dark with no master automation");
    let mut volume = quiet.clone();
    volume.master.automation.curves.push(curve(Aim::Gain));
    let mut knob = quiet.clone();
    knob.master.automation.curves.push(curve(Aim::knob(0, "STRIP", "PAN")));
    let mut wet = quiet.clone();
    wet.master.automation.curves.push(curve(Aim::Wet(0)));
    let mut swung = quiet.clone();
    swung.master.automation.lfos.push(lfo(Aim::knob(0, "STRIP", "GAIN"), SWING));
    for (what, project) in [("a volume curve", volume), ("a pan curve on its Utility", knob), ("a wet curve on its Utility", wet), ("a running LFO on its Utility", swung)] {
        let mut app = opened(&project);
        assert!(panel_lit(&mut app), "wanted the master fader's dot lit by {what}, found dots at {:?}", dots(&painted(&mut app)));
    }
}

#[test]
fn the_master_dot_ignores_track_and_return_automation() {
    let mut project = alone(curved(Aim::Gain));
    project.sends[SEND_A].automation.curves.push(curve(Aim::Gain));
    let mut app = opened(&project);
    assert!(lit(&mut app, 0), "wanted the track's own dot lit by its volume curve");
    assert!(!panel_lit(&mut app), "wanted the master fader's dot dark while only a track and a return are automated");
}

#[test]
fn a_returns_dot_lights_for_its_automation_once_shown() {
    let swung = |project: &mut Project| {
        project.sends[SEND_A].rack = vec![effect(Kind::Utility)];
        project.sends[SEND_A].automation.lfos.push(lfo(Aim::knob(0, "STRIP", "GAIN"), SWING));
    };
    let curved_return = |project: &mut Project| project.sends[SEND_A].automation.curves.push(curve(Aim::Gain));
    for (what, automate) in [("a volume curve", &curved_return as &dyn Fn(&mut Project)), ("a running LFO", &swung)] {
        let mut project = alone(plain());
        automate(&mut project);
        let mut app = opened(&project);
        assert!(!panel_lit(&mut app), "wanted the master's dot dark before return A is shown, return A holding {what}");
        show_return(&mut app, SEND_A);
        assert!(panel_lit(&mut app), "wanted return A's fader dot lit by {what} once its cell is pressed, found dots at {:?}", dots(&painted(&mut app)));
    }
}

#[test]
fn a_return_without_automation_keeps_its_dot_dark_beside_an_automated_master() {
    let mut project = alone(plain());
    project.master.automation.curves.push(curve(Aim::Gain));
    project.sends[SEND_B].automation.curves.push(curve(Aim::Gain));
    let mut app = opened(&project);
    assert!(panel_lit(&mut app), "wanted the master's dot lit by its volume curve");
    show_return(&mut app, SEND_A);
    assert!(!panel_lit(&mut app), "wanted return A's fader dot dark, only the master and return B automated");
    show_return(&mut app, SEND_B);
    assert!(panel_lit(&mut app), "wanted return B's fader dot lit by its volume curve once its cell is pressed");
}

#[test]
fn a_curve_an_agent_writes_lights_the_dot_and_clearing_it_darkens_it() {
    let mut app = opened(&song(vec![(plain(), false), (plain(), false)]));
    assert!(!lit(&mut app, 1), "wanted the second track's dot dark before the agent writes");
    let lanes = [("a volume curve", r#"[{"param":"gain","nodes":[{"beat":0,"value":0.5},{"beat":4,"value":1}]}]"#), ("a send curve", r#"[{"send":0,"nodes":[{"beat":0,"value":0},{"beat":4,"value":1}]}]"#)];
    for (what, value) in lanes {
        let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/1/curves","value":{value}}}"#));
        assert!(!reply.failed, "wanted {what} written by the agent, got {}", reply.text);
        assert!(lit(&mut app, 1), "wanted the second track's dot lit by {what} the agent wrote");
        assert!(!lit(&mut app, 0), "wanted the first track's dot still dark after the agent wrote on the second");
        let reply = call(&mut app, "write", r#"{"path":"tracks/1/curves","value":[]}"#);
        assert!(!reply.failed, "wanted the agent's curves cleared, got {}", reply.text);
        assert!(!lit(&mut app, 1), "wanted the second track's dot dark again once the agent cleared {what}");
    }
}

#[test]
fn an_lfo_an_agent_writes_lights_the_dot() {
    let mut app = opened(&alone(plain()));
    let mut swung = alone(plain());
    swung.tracks[0].automation.lfos.push(lfo(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"), SWING));
    let written = swung.to_json();
    let lfos = written.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.first()).and_then(|track| track.get("lfos")).expect("wanted the song file to write the track's LFOs");
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/lfos","value":{}}}"#, lfos.write()));
    assert!(!reply.failed, "wanted the agent's LFO written, got {}", reply.text);
    assert!(lit(&mut app, 0), "wanted the track's fader dot lit by a running LFO the agent wrote");
}
