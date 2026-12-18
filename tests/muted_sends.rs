use bp::app::{App, Request};
use bp::arp::Arp;
use bp::audio::vision::Seer;
use bp::audio::{Audio, Renderer, Tail};
use bp::fx::params::{Delay, DelayMode};
use bp::fx::{self, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::mcp::{Call, Pulse, Reply};
use bp::project::{Clip, Project, Row, TICKS_PER_BAR, Track, VELOCITY};
use std::f64::consts::PI;
use std::time::Duration;
use support::{AUDIBLE, BLOCK, HEIGHT, LEVEL, SAMPLE_RATE, SEND, WIDTH, bounce, core, first_difference, midi, peak};

const SEND_A: usize = 0;
const SEND_B: usize = 1;
const SENDER: usize = 0;
const OTHER: usize = 1;
const GROUP: usize = 0;
const KICK: usize = 1;
const SNARE: usize = 2;
const BASS: usize = 3;
const BLOCKS: usize = 240;
const CHANGE_AT: usize = 100;
const STOP_AT: usize = 80;
const REPLAY_AT: usize = 120;
const SPAN: (i32, i32) = (0, TICKS_PER_BAR);
const FLOOR_DB: f64 = -120.0;
const PATIENCE: Duration = Duration::from_secs(120);
const TICK: f32 = 0.01;
const PAUSE: Duration = Duration::from_millis(2);
const LIVE_PITCH: u8 = 60;
const FADE: usize = 960;

fn playing(pitch: u8) -> Track {
    Track { rack: vec![midi(Arp::DEFAULT), core(LEVEL)], clips: vec![Clip::chord(0, String::new(), &[pitch])], ..Track::blank() }
}

fn echoing() -> Row {
    Row::Effect(Slot::new(Kind::Delay))
}

fn reversing() -> Row {
    Row::Effect(Slot { params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: 250.0, time_r_ms: 250.0, feedback: 0.0, forward: 0.0, reverse: 1.0, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn limiter() -> Row {
    let mut slot = Slot::new(Kind::Utility);
    if let fx::Params::Utility(p) = &mut slot.params {
        p.limit = true;
        p.hard = false;
        p.ceiling_db = 0.0;
        p.lookahead_ms = 1.5;
    }
    Row::Effect(slot)
}

fn two(return_rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(SENDER, playing(60));
    project.add_track_outside(OTHER, playing(67));
    project.tracks[SENDER].sends[SEND_A] = SEND;
    project.sends[SEND_A].rack = return_rack;
    project
}

fn grouped(return_rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track(GROUP, Track::group());
    for (track, pitch) in [(KICK, 36), (SNARE, 64), (BASS, 48)] {
        project.add_track(track, playing(pitch));
    }
    project.tracks[BASS].inside = false;
    project.sends[SEND_A].rack = return_rack;
    project
}

fn unsent(project: &Project, tracks: &[usize]) -> Project {
    let mut quiet = project.clone();
    for &track in tracks {
        quiet.tracks[track].sends = [0.0; bp::project::SEND_COUNT];
    }
    quiet
}

fn unplayed(project: &Project, tracks: &[usize]) -> Project {
    let mut quiet = project.clone();
    for &track in tracks {
        quiet.tracks[track].clips.clear();
    }
    quiet
}

fn muted(project: &Project, track: usize) -> Project {
    let mut quiet = project.clone();
    quiet.tracks[track].mute = true;
    quiet
}

fn soloed(project: &Project, track: usize) -> Project {
    let mut alone = project.clone();
    alone.tracks[track].solo = true;
    alone
}

fn opened(project: &Project, alone: Option<usize>, seer: Seer) -> (Audio, Renderer) {
    let (mut audio, renderer) = Audio::open(SAMPLE_RATE, BLOCK, seer);
    audio.sync(project, alone, &[], &[]);
    (audio, renderer)
}

fn block(renderer: &mut Renderer) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    renderer.render(&mut l, &mut r);
    l.extend_from_slice(&r);
    l
}

fn changed(first: &Project, at: usize, then: &Project, alone: Option<usize>) -> Vec<Vec<f32>> {
    let (mut audio, mut renderer) = opened(first, alone, support::inline());
    audio.play(0.0);
    (0..BLOCKS)
        .map(|index| {
            if index == at {
                audio.sync(then, alone, &[], &[]);
            }
            block(&mut renderer)
        })
        .collect()
}

fn live(project: &Project, alone: Option<usize>) -> Vec<Vec<f32>> {
    changed(project, BLOCKS, project, alone)
}

fn restarted(first: &Project, then: &Project, alone: Option<usize>) -> Vec<Vec<f32>> {
    let (mut audio, mut renderer) = opened(first, alone, support::inline());
    audio.play(0.0);
    (0..BLOCKS)
        .map(|index| {
            if index == STOP_AT {
                audio.stop();
            }
            if index == STOP_AT + 1 {
                audio.sync(then, alone, &[], &[]);
            }
            if index == REPLAY_AT {
                audio.play(0.0);
            }
            block(&mut renderer)
        })
        .collect()
}

fn raised(step: usize) -> f32 {
    match step {
        0 => 0.0,
        step if step >= FADE => 1.0,
        step => (0.5 - 0.5 * (PI * step as f64 / FADE as f64).cos()) as f32,
    }
}

fn falling(frame: usize) -> f32 {
    raised(FADE.saturating_sub(frame + 1))
}

fn rising(frame: usize) -> f32 {
    raised(frame + 1)
}

fn gated(sent: &[Vec<f32>], from: usize, gate: fn(usize) -> f32) -> Vec<Vec<f32>> {
    sent.iter()
        .enumerate()
        .map(|(index, samples)| {
            if index < from {
                return samples.clone();
            }
            samples.iter().enumerate().map(|(i, sample)| 0.0 + sample * 2.0 * (SEND * gate((index - from) * BLOCK + i % BLOCK))).collect()
        })
        .collect()
}

fn exported(project: &Project) -> Vec<u8> {
    bounce(project, &[], SPAN, Tail::Rings).expect("wanted the bar exported")
}

fn sends_nothing(silent: &Project, without: &Project, what: &str) {
    assert_eq!(first_difference(&live(silent, Some(SEND_A)), &live(without, Some(SEND_A))), None, "{what}: return A heard alone is not what it is with those sends at zero, block");
    assert_eq!(first_difference(&live(silent, None), &live(without, None)), None, "{what}: the mix is not what it is with those sends at zero, block");
    assert!(exported(silent) == exported(without), "{what}: the export is not what it is with those sends at zero");
}

fn sends_something(heard: &Project, without: &Project, what: &str) {
    assert!(peak(&live(heard, Some(SEND_A))) > AUDIBLE, "{what}: return A heard alone is silent, so the test proves nothing");
    assert!(first_difference(&live(heard, Some(SEND_A)), &live(without, Some(SEND_A))).is_some(), "{what}: return A heard alone is the same with the sends at zero, so the test proves nothing");
    assert!(exported(heard) != exported(without), "{what}: the export is the same with the sends at zero, so the test proves nothing");
}

fn listened(app: &mut App, args: &str) -> Json {
    let (listen, waiting) = Call::new("listen", json::parse(args).unwrap_or_else(|| panic!("wanted {args} to parse")));
    app.deliver(listen);
    let answer = std::thread::spawn(move || waiting.reply(PATIENCE, &Pulse::default()));
    while !answer.is_finished() {
        app.tick(TICK);
        for request in app.take_requests() {
            if let Request::Exported { path, .. } = request {
                app.exported(path, true);
            }
        }
        std::thread::sleep(PAUSE);
    }
    let reply: Reply = answer.join().expect("wanted the listen answered");
    assert!(!reply.failed, "wanted listen {args} answered, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted listen {args} to answer JSON, got {}", reply.text))
}

fn app(project: &Project) -> App {
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn return_peak(app: &mut App) -> f64 {
    let reply = listened(app, &format!(r#"{{"return":{SEND_A}}}"#));
    reply.get("peakDb").and_then(Json::as_f64).unwrap_or_else(|| panic!("wanted the return listen to report peakDb, got {}", reply.write()))
}

fn sounding_returns(app: &mut App) -> Vec<String> {
    let reply = listened(app, "{}");
    let returns = reply.get("returns").and_then(Json::as_array).unwrap_or_else(|| panic!("wanted the mix listen to list returns, got {}", reply.write()));
    returns.iter().filter_map(|entry| entry.get("path").and_then(Json::as_str).map(String::from)).collect()
}

#[test]
fn a_muted_track_puts_nothing_into_its_return() {
    let sending = two(vec![echoing()]);
    sends_something(&sending, &unsent(&sending, &[SENDER]), "an unmuted sender");
    let silent = muted(&sending, SENDER);
    sends_nothing(&silent, &unsent(&silent, &[SENDER]), "a muted track with send A up");
    assert_eq!(peak(&live(&muted(&two(Vec::new()), SENDER), Some(SEND_A))), 0.0, "return A, with nothing on it to ring, carried sound from a muted track");
}

#[test]
fn a_muted_track_sends_nothing_to_any_return() {
    let mut bare = two(Vec::new());
    bare.tracks[SENDER].sends[SEND_B] = SEND;
    let quiet = muted(&bare, SENDER);
    for send in [SEND_A, SEND_B] {
        assert!(peak(&live(&bare, Some(send))) > AUDIBLE, "return {send} heard alone is silent while its sender is unmuted");
        assert_eq!(peak(&live(&quiet, Some(send))), 0.0, "return {send}, with nothing on it to ring, carried sound from a muted track");
    }
    let mut sending = two(vec![echoing()]);
    sending.tracks[SENDER].sends[SEND_B] = SEND;
    sending.sends[SEND_B].rack = vec![echoing()];
    let silent = muted(&sending, SENDER);
    sends_nothing(&silent, &unsent(&silent, &[SENDER]), "a muted track sending to two returns");
}

#[test]
fn a_muted_latent_track_feeds_no_latent_return() {
    let mut sending = two(vec![limiter(), echoing()]);
    sending.tracks[SENDER].rack.push(limiter());
    sends_something(&sending, &unsent(&sending, &[SENDER]), "an unmuted latent sender");
    let silent = muted(&sending, SENDER);
    sends_nothing(&silent, &unsent(&silent, &[SENDER]), "a muted track behind a limiter, sending to a limited return");
}

#[test]
fn a_member_of_a_muted_group_sends_nothing() {
    let mut sending = grouped(vec![echoing()]);
    sending.tracks[KICK].sends[SEND_A] = SEND;
    sends_something(&sending, &unsent(&sending, &[KICK]), "an unmuted member");
    let silent = muted(&sending, GROUP);
    sends_nothing(&silent, &unsent(&silent, &[KICK]), "a member of a muted group with send A up");
}

#[test]
fn a_muted_group_sends_nothing_of_its_members() {
    let mut sending = grouped(vec![echoing()]);
    sending.tracks[GROUP].sends[SEND_A] = SEND;
    sending.tracks[KICK].sends[SEND_A] = SEND;
    sends_something(&sending, &unsent(&sending, &[GROUP, KICK]), "an unmuted group");
    let silent = muted(&sending, GROUP);
    sends_nothing(&silent, &unsent(&silent, &[GROUP, KICK]), "a muted group and its member, both with send A up");
}

#[test]
fn a_groups_send_leaves_out_its_muted_member() {
    let mut sending = grouped(vec![echoing()]);
    sending.tracks[GROUP].sends[SEND_A] = SEND;
    let silent = muted(&sending, KICK);
    assert!(peak(&live(&silent, Some(SEND_A))) > AUDIBLE, "the group's send went silent with only one member muted");
    let without = unplayed(&silent, &[KICK]);
    assert_eq!(first_difference(&live(&silent, Some(SEND_A)), &live(&without, Some(SEND_A))), None, "return A fed by the group still carried its muted member, block");
    assert!(exported(&silent) == exported(&without), "the export of the group's send still carried its muted member");
}

#[test]
fn a_track_silenced_by_another_tracks_solo_sends_nothing() {
    let sending = two(vec![echoing()]);
    let silent = soloed(&sending, OTHER);
    sends_nothing(&silent, &unsent(&silent, &[SENDER]), "a track silenced by another track's solo with send A up");
}

#[test]
fn a_member_silenced_by_a_solo_sends_nothing() {
    let mut sending = grouped(vec![echoing()]);
    sending.tracks[SNARE].sends[SEND_A] = SEND;
    let inside = soloed(&sending, KICK);
    sends_nothing(&inside, &unsent(&inside, &[SNARE]), "a member silenced by its sibling's solo");
    let outside = soloed(&sending, BASS);
    sends_nothing(&outside, &unsent(&outside, &[SNARE]), "a member silenced by a solo outside its group");
}

#[test]
fn a_muted_track_played_live_while_stopped_sends_nothing() {
    let silent = muted(&two(Vec::new()), SENDER);
    let render = |project: &Project| -> Vec<Vec<f32>> {
        let (audio, mut renderer) = opened(project, Some(SEND_A), support::inline());
        audio.note_on(SENDER, LIVE_PITCH, VELOCITY);
        (0..BLOCKS).map(|_| block(&mut renderer)).collect()
    };
    let heard = render(&two(Vec::new()));
    assert!(peak(&heard) > AUDIBLE, "a live note on an unmuted sender put nothing into return A, so the test proves nothing");
    assert_eq!(peak(&render(&silent)), 0.0, "a live note on a muted track reached return A");
}

fn moved_at(from: &Project, to: &Project) -> Option<usize> {
    first_difference(&changed(from, CHANGE_AT, to, Some(SEND_A)), &live(from, Some(SEND_A)))
}

fn moves_with_the_send(switch: (&Project, &Project), pull: (&Project, &Project), what: &str) {
    let switched = moved_at(switch.0, switch.1);
    assert!(switched.is_some_and(|block| block >= CHANGE_AT), "{what}: wanted return A untouched until the change at block {CHANGE_AT} and moved after it, first moved at block {switched:?}");
    assert_eq!(switched, moved_at(pull.0, pull.1), "{what}: the fade does not reach return A at the block the send's own glide does, block");
}

#[test]
fn muting_mid_playback_fades_the_send_out_over_20_ms() {
    let sending = two(Vec::new());
    let never_muted = live(&sending, Some(SEND_A));
    let heard = changed(&sending, CHANGE_AT, &muted(&sending, SENDER), Some(SEND_A));
    assert!(peak(&heard[..CHANGE_AT]) > AUDIBLE, "return A was silent before the mute, so the test proves nothing");
    assert_eq!(first_difference(&heard, &gated(&never_muted, CHANGE_AT, falling)), None, "return A, with nothing on it to ring, is not its only sender's send falling over {FADE} frames of raised cosine from the block of the mute, block");
    assert_eq!(peak(&heard[CHANGE_AT + FADE.div_ceil(BLOCK)..]), 0.0, "return A still sounded {FADE} frames after its only sender was muted");
}

#[test]
fn muting_mid_playback_fades_the_sends_from_the_block_pulling_them_down_starts() {
    let sending = two(vec![echoing()]);
    moves_with_the_send((&sending, &muted(&sending, SENDER)), (&sending, &unsent(&sending, &[SENDER])), "muting mid-playback");
    let muting = changed(&sending, CHANGE_AT, &muted(&sending, SENDER), Some(SEND_A));
    assert!(peak(&muting[CHANGE_AT..]) > AUDIBLE, "the return's delay did not ring out after the mute");
}

#[test]
fn muting_a_latent_track_mid_playback_fades_its_send_from_the_block_pulling_it_down_starts() {
    let mut sending = two(vec![limiter(), echoing()]);
    sending.tracks[SENDER].rack.push(limiter());
    moves_with_the_send((&sending, &muted(&sending, SENDER)), (&sending, &unsent(&sending, &[SENDER])), "muting a latent track mid-playback");
}

#[test]
fn muting_a_group_mid_playback_fades_its_and_its_members_sends_from_the_block_pulling_them_down_starts() {
    let mut sending = grouped(vec![echoing()]);
    sending.tracks[GROUP].sends[SEND_A] = SEND;
    sending.tracks[KICK].sends[SEND_A] = SEND;
    moves_with_the_send((&sending, &muted(&sending, GROUP)), (&sending, &unsent(&sending, &[GROUP, KICK])), "muting a group mid-playback");
}

#[test]
fn soloing_another_track_mid_playback_fades_the_send_as_muting_it_does() {
    let sending = two(vec![echoing()]);
    let soloing = changed(&sending, CHANGE_AT, &soloed(&sending, OTHER), Some(SEND_A));
    let muting = changed(&sending, CHANGE_AT, &muted(&sending, SENDER), Some(SEND_A));
    assert!(first_difference(&soloing, &live(&sending, Some(SEND_A))).is_some(), "soloing another track mid-playback left return A as it was, so the test proves nothing");
    assert_eq!(first_difference(&soloing, &muting), None, "soloing another track mid-playback is not fading the send as muting it at the same block does, block");
}

#[test]
fn muting_while_stopped_holds_when_playback_starts_again() {
    let sending = two(vec![echoing()]);
    let silent = muted(&sending, SENDER);
    let muting = restarted(&sending, &silent, Some(SEND_A));
    let unplaying = restarted(&sending, &unplayed(&silent, &[SENDER]), Some(SEND_A));
    let played = first_difference(&restarted(&sending, &sending, Some(SEND_A)), &restarted(&sending, &unplayed(&sending, &[SENDER]), Some(SEND_A)));
    assert!(played.is_some_and(|block| block >= REPLAY_AT), "an unmuted sender put nothing of its notes into return A once playback started again, so the test proves nothing, first apart at block {played:?}");
    assert_eq!(first_difference(&muting, &unplaying), None, "a sender muted while stopped put its notes into return A when playback started again, block");
    let dry = two(Vec::new());
    let bare = restarted(&dry, &muted(&dry, SENDER), Some(SEND_A));
    assert!(peak(&bare[..STOP_AT]) > AUDIBLE, "return A was silent before the stop, so the test proves nothing");
    assert_eq!(peak(&bare[REPLAY_AT..]), 0.0, "return A sounded when playback started again after its only sender was muted while stopped");
}

#[test]
fn unmuting_fades_the_send_back_in_over_20_ms() {
    let sending = two(vec![echoing()]);
    let silent = muted(&sending, SENDER);
    moves_with_the_send((&silent, &sending), (&unsent(&sending, &[SENDER]), &sending), "unmuting mid-playback");
    let unmuting = changed(&silent, CHANGE_AT, &sending, Some(SEND_A));
    assert!(peak(&unmuting[CHANGE_AT..]) > AUDIBLE, "return A stayed silent after its sender was unmuted");
    let dry = two(Vec::new());
    let bare = changed(&muted(&dry, SENDER), CHANGE_AT, &dry, Some(SEND_A));
    let never_muted = live(&dry, Some(SEND_A));
    assert_eq!(peak(&bare[..CHANGE_AT]), 0.0, "return A sounded while its only sender was muted");
    assert_eq!(first_difference(&bare[CHANGE_AT..], &gated(&never_muted, CHANGE_AT, rising)[CHANGE_AT..]), None, "return A after the unmute is not its only sender's send rising over {FADE} frames of raised cosine to what it is when never muted, block after the unmute");
}

#[test]
fn a_reversed_return_hears_nothing_from_a_muted_track() {
    let sending = two(vec![reversing()]);
    assert!(peak(&live(&sending, Some(SEND_A))) > AUDIBLE, "the reversed return is silent while its sender is unmuted, so the test proves nothing");
    let silent = muted(&sending, SENDER);
    sends_nothing(&silent, &unsent(&silent, &[SENDER]), "a muted track sending to a reversed return");
    let mut shared = two(vec![reversing()]);
    shared.tracks[OTHER].sends[SEND_A] = SEND;
    let silent = muted(&shared, SENDER);
    sends_nothing(&silent, &unsent(&silent, &[SENDER]), "a muted track sharing a reversed return");
}

#[test]
fn muting_mid_playback_drops_the_track_from_a_reversed_return_at_once() {
    let sending = two(vec![reversing()]);
    let muting = changed(&sending, CHANGE_AT, &muted(&sending, SENDER), Some(SEND_A));
    let pulling = changed(&sending, CHANGE_AT, &unsent(&sending, &[SENDER]), Some(SEND_A));
    assert_eq!(first_difference(&muting, &pulling), None, "muting mid-playback is not pulling the send to a reversed return to zero at the same block, block");
}

#[test]
fn a_muted_track_is_heard_on_no_return_by_listen() {
    let sending = two(vec![echoing()]);
    let mut heard = app(&sending);
    assert!(return_peak(&mut heard) > FLOOR_DB, "listen heard nothing on return A from an unmuted sender, so the test proves nothing");
    assert_eq!(sounding_returns(&mut heard), vec![format!("returns/{SEND_A}")], "a mix listen did not list return A as sounding from an unmuted sender");
    let mut silent = app(&muted(&sending, SENDER));
    assert_eq!(return_peak(&mut silent), FLOOR_DB, "listen to return A heard a muted track");
    assert_eq!(sounding_returns(&mut silent), Vec::<String>::new(), "a mix listen listed a return fed only by a muted track as sounding");
}

#[test]
fn a_member_of_a_muted_group_and_a_track_silenced_by_a_solo_are_heard_on_no_return_by_listen() {
    let mut group_muted = grouped(vec![echoing()]);
    group_muted.tracks[KICK].sends[SEND_A] = SEND;
    group_muted.tracks[GROUP].mute = true;
    assert_eq!(return_peak(&mut app(&group_muted)), FLOOR_DB, "listen to return A heard a member of a muted group");
    let solo_elsewhere = soloed(&two(vec![echoing()]), OTHER);
    assert_eq!(return_peak(&mut app(&solo_elsewhere)), FLOOR_DB, "listen to return A heard a track silenced by another track's solo");
}
