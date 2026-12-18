use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::{Fill, Rect, Tone};
use bp::face::{DOT, DOT_INSET};
use bp::fx::Kind;
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Aim, Curve, LaneLfo, Node, Project, TICKS_PER_BEAT, Track};
use support::{CORE_ROW, LEVEL, WIDTH, call, core, effect, midi, session};

const TALL: i32 = 1200;
const RAIL: i32 = 45;
const TILE: i32 = 120;
const VOL_W: i32 = 28;
const FOLD_MARK: (i32, i32) = (16, 62);
const STEP: usize = 2;
const AUTO_BUTTON: usize = 14;
const UTILITY_ROW: usize = CORE_ROW + 1;
const DELAY_ROW: usize = CORE_ROW + 2;
const GROUP: usize = 0;
const BASS: usize = 3;
const SECOND_GROUP: usize = 2;
const SEND_A: usize = 0;
const LOW: f32 = 0.2;
const HIGH: f32 = 0.8;
const SPAN_BEATS: i32 = 4;
const SWING: f64 = 0.5;
const STILL: f64 = 0.0;

fn curve(aim: Aim) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![Node { tick: 0, travel: LOW, bend: 0.0 }, Node { tick: SPAN_BEATS * TICKS_PER_BEAT, travel: HIGH, bend: 0.0 }] }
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
    track.automation.lfos.push(LaneLfo { amount, ..LaneLfo::blank(aim) });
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

fn group_of(own: Track) -> Track {
    Track { group: true, rack: Vec::new(), ..own }
}

fn drums(group: Track, kick: Track, snare: Track, folded: bool) -> Project {
    let mut project = song(vec![(group_of(group), false), (kick, true), (snare, true), (plain(), false)]);
    project.tracks[GROUP].folded = folded;
    project
}

fn two_groups(first: Track, second: Track) -> Project {
    let mut project = song(vec![(Track::group(), false), (first, true), (Track::group(), false), (second, true)]);
    project.tracks[GROUP].folded = true;
    project.tracks[SECOND_GROUP].folded = true;
    project
}

fn opened(project: &Project) -> App {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", project.to_json().write());
    let mut app = App::new();
    app.resume(&session);
    app.draw(WIDTH, TALL);
    app.take_requests();
    app
}

fn press_a(app: &mut App) {
    app.event(Event::Key { key: Key::Char('a'), shift: false, command: false, repeat: false });
    app.draw(WIDTH, TALL);
}

fn state(app: &mut App) -> (String, Vec<bool>) {
    let json = session(app);
    let auto = json.get("auto").and_then(Json::as_str).unwrap_or("off").to_string();
    let project = Project::from_json(json.get("project").expect("wanted the session to hold the project")).expect("wanted the remembered project to read");
    (auto, project.tracks.iter().map(|track| track.folded).collect())
}

fn folds(project: &Project) -> Vec<bool> {
    project.tracks.iter().map(|track| track.folded).collect()
}

fn to_all(app: &mut App) -> (String, Vec<bool>) {
    press_a(app);
    press_a(app);
    state(app)
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.event(Event::Leave);
    app.draw(WIDTH, TALL);
}

fn auto_button(app: &mut App) -> Rect {
    let mut found: Vec<Rect> = Vec::new();
    for x in (0..WIDTH).step_by(STEP) {
        app.event(Event::Move { x, y: RAIL / 2 });
        if let Some(rect) = app.draw(WIDTH, TALL).iter().find(|fill| fill.tone == Tone::Ink375 && fill.rect.y < RAIL && fill.rect.h >= 30).map(|fill| fill.rect)
            && found.last() != Some(&rect)
        {
            found.push(rect);
        }
    }
    app.event(Event::Leave);
    app.draw(WIDTH, TALL);
    *found.get(AUTO_BUTTON).unwrap_or_else(|| panic!("wanted AUTO as the fifteenth header button, found {} buttons", found.len()))
}

fn fader_dots(fills: &[Fill]) -> usize {
    let x = TILE + VOL_W - DOT_INSET - DOT;
    let haloed = |y: i32| fills.iter().any(|fill| fill.tone == Tone::Ground && fill.rect == Rect::new(x - 1, y - 1, DOT + 2, DOT + 2));
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.x == x && fill.rect.w == DOT && fill.rect.h == DOT && haloed(fill.rect.y)).count()
}

#[test]
fn the_track_step_of_the_cycler_unfolds_nothing() {
    let project = drums(Track::group(), plain(), curved(Aim::Gain), true);
    let mut app = opened(&project);
    press_a(&mut app);
    let (auto, folded) = state(&mut app);
    assert_eq!(auto, "track", "wanted one press of A to show the selected track's lanes");
    assert_eq!(folded, folds(&project), "wanted the automated group still folded on the TRACK step");
}

#[test]
fn reaching_all_unfolds_a_folded_group_holding_an_automated_track() {
    let mut app = opened(&drums(Track::group(), plain(), curved(Aim::Gain), true));
    let (auto, folded) = to_all(&mut app);
    assert_eq!(auto, "all", "wanted a second press of A to show every track's lanes");
    assert!(!folded[GROUP], "wanted the group unfolded on ALL, its snare carrying a volume curve");
}

#[test]
fn reaching_all_unfolds_a_folded_group_with_automation_of_its_own() {
    let mut curved_group = Track::group();
    curved_group.automation.curves.push(curve(Aim::Gain));
    let mut swung_group = Track::group();
    swung_group.automation.lfos.push(LaneLfo { amount: SWING, ..LaneLfo::blank(Aim::Gain) });
    for (what, group) in [("a volume curve", curved_group), ("a running LFO on its volume", swung_group)] {
        let mut app = opened(&drums(group, plain(), plain(), true));
        let (auto, folded) = to_all(&mut app);
        assert_eq!(auto, "all", "wanted two presses of A to reach ALL");
        assert!(!folded[GROUP], "wanted the group unfolded on ALL by {what} of its own, its members plain");
    }
}

#[test]
fn reaching_all_unfolds_a_group_for_any_kind_of_member_automation() {
    let members = [
        ("a pan curve", curved(Aim::knob(UTILITY_ROW, "STRIP", "PAN"))),
        ("a send curve", curved(Aim::Send(SEND_A))),
        ("a device knob curve", curved(Aim::knob(DELAY_ROW, "TIME", "DRY"))),
        ("a synth knob curve", curved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"))),
        ("a wet curve", curved(Aim::Wet(DELAY_ROW))),
        ("a running LFO", waved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF"), SWING)),
    ];
    for (what, kick) in members {
        let mut app = opened(&drums(Track::group(), kick, plain(), true));
        let (_, folded) = to_all(&mut app);
        assert!(!folded[GROUP], "wanted the group unfolded on ALL by {what} on its kick");
    }
}

#[test]
fn a_folded_group_with_no_automation_stays_folded_on_all() {
    for (what, snare) in [("plain members", plain()), ("an LFO at amount 0 on its snare", waved(Aim::Gain, STILL))] {
        let mut app = opened(&drums(Track::group(), plain(), snare, true));
        let (auto, folded) = to_all(&mut app);
        assert_eq!(auto, "all", "wanted two presses of A to reach ALL");
        assert!(folded[GROUP], "wanted the group left folded on ALL with {what}");
    }
}

#[test]
fn a_track_outside_the_group_does_not_unfold_it() {
    let mut project = drums(Track::group(), plain(), plain(), true);
    project.tracks[BASS].automation.curves.push(curve(Aim::Gain));
    let mut app = opened(&project);
    let (_, folded) = to_all(&mut app);
    assert!(folded[GROUP], "wanted the group left folded on ALL while only the bass outside it is automated");
}

#[test]
fn master_and_return_automation_unfold_no_group() {
    let mut project = drums(Track::group(), plain(), plain(), true);
    project.master.automation.curves.push(curve(Aim::Gain));
    project.sends[SEND_A].automation.curves.push(curve(Aim::Gain));
    let mut app = opened(&project);
    let (_, folded) = to_all(&mut app);
    assert!(folded[GROUP], "wanted the group left folded on ALL while only the master and return A are automated");
}

#[test]
fn only_the_automated_one_of_two_folded_groups_unfolds() {
    let mut app = opened(&two_groups(curved(Aim::knob(CORE_ROW, "FILTER", "CUTOFF")), plain()));
    let (_, folded) = to_all(&mut app);
    assert_eq!((folded[GROUP], folded[SECOND_GROUP]), (false, true), "wanted the first group, its member automated, unfolded and the second, plain, still folded");
    let mut app = opened(&two_groups(plain(), curved(Aim::Send(SEND_A))));
    let (_, folded) = to_all(&mut app);
    assert_eq!((folded[GROUP], folded[SECOND_GROUP]), (true, false), "wanted the second group, its member automated, unfolded and the first, plain, still folded");
}

#[test]
fn an_open_automated_group_stays_open_on_all() {
    let mut app = opened(&drums(Track::group(), plain(), curved(Aim::Gain), false));
    let (_, folded) = to_all(&mut app);
    assert!(!folded[GROUP], "wanted an open group with an automated member left open on ALL, not folded by it");
}

#[test]
fn leaving_all_by_the_cycler_keeps_groups_as_they_are() {
    let mut app = opened(&two_groups(curved(Aim::Gain), plain()));
    to_all(&mut app);
    press_a(&mut app);
    let (auto, folded) = state(&mut app);
    assert_eq!(auto, "off", "wanted a third press of A to hide the lanes");
    assert_eq!((folded[GROUP], folded[SECOND_GROUP]), (false, true), "wanted the group ALL unfolded to stay open and the plain group to stay folded after leaving ALL");
}

#[test]
fn leaving_all_by_escape_keeps_groups_as_they_are() {
    let mut app = opened(&two_groups(curved(Aim::Gain), plain()));
    to_all(&mut app);
    app.event(Event::Key { key: Key::Escape, shift: false, command: false, repeat: false });
    let (auto, folded) = state(&mut app);
    assert_eq!(auto, "off", "wanted Escape to hide the lanes");
    assert_eq!((folded[GROUP], folded[SECOND_GROUP]), (false, true), "wanted the unfolded group to stay open and the plain group folded after Escape leaves ALL");
}

#[test]
fn the_auto_header_button_unfolds_on_all_and_a_right_click_leaving_keeps_it_open() {
    let mut app = opened(&drums(Track::group(), plain(), curved(Aim::Send(SEND_A)), true));
    let button = auto_button(&mut app);
    let middle = (button.x + button.w / 2, button.y + button.h / 2);
    click(&mut app, middle);
    let (auto, folded) = state(&mut app);
    assert_eq!((auto.as_str(), folded[GROUP]), ("track", true), "wanted one press of AUTO to show TRACK with the group still folded");
    click(&mut app, middle);
    let (auto, folded) = state(&mut app);
    assert_eq!((auto.as_str(), folded[GROUP]), ("all", false), "wanted a second press of AUTO to reach ALL and unfold the group");
    app.event(Event::Move { x: middle.0, y: middle.1 });
    app.event(Event::RightDown { x: middle.0, y: middle.1 });
    app.event(Event::Up { x: middle.0, y: middle.1 });
    app.event(Event::Leave);
    let (auto, folded) = state(&mut app);
    assert_eq!((auto.as_str(), folded[GROUP]), ("off", false), "wanted a right-click on AUTO to hide the lanes and leave the group open");
}

#[test]
fn a_group_folded_again_unfolds_on_the_next_trip_to_all() {
    let mut app = opened(&drums(Track::group(), curved(Aim::Gain), plain(), true));
    to_all(&mut app);
    press_a(&mut app);
    click(&mut app, FOLD_MARK);
    let (auto, folded) = state(&mut app);
    assert_eq!((auto.as_str(), folded[GROUP]), ("off", true), "wanted the fold arrow to fold the group again with the lanes hidden");
    let (auto, folded) = to_all(&mut app);
    assert_eq!((auto.as_str(), folded[GROUP]), ("all", false), "wanted the next trip to ALL to unfold the group again");
}

#[test]
fn a_curve_an_agent_writes_unfolds_its_group_on_all() {
    let mut app = opened(&drums(Track::group(), plain(), plain(), true));
    let reply = call(&mut app, "write", r#"{"path":"tracks/2/curves","value":[{"param":"gain","nodes":[{"beat":0,"value":0.5},{"beat":4,"value":1}]}]}"#);
    assert!(!reply.failed, "wanted the agent's volume curve written on the snare, got {}", reply.text);
    let (auto, folded) = to_all(&mut app);
    assert_eq!((auto.as_str(), folded[GROUP]), ("all", false), "wanted ALL to unfold the group once an agent wrote a curve on its snare");
}

#[test]
fn reaching_all_shows_the_automated_members_own_tile() {
    let mut app = opened(&drums(Track::group(), plain(), curved(Aim::Gain), true));
    let before = fader_dots(&app.draw(WIDTH, TALL).to_vec());
    assert_eq!(before, 1, "wanted only the folded group's fader dot lit, its members hidden");
    to_all(&mut app);
    let after = fader_dots(&app.draw(WIDTH, TALL).to_vec());
    assert_eq!(after, 2, "wanted the snare's own tile shown on ALL beside the group, both fader dots lit");
}
