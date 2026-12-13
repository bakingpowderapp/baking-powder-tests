use bp::app::{App, Event, Opened, Request};
use bp::arp::{Arp, Articulation, Transport};
use bp::audio::{Audio, Tail};
use bp::core::Params as CoreParams;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{LABEL_SCALE, READOUT_SCALE, VALUE_SCALE};
use bp::font;
use bp::fx::params::{Delay, DelayMode, Reverb, Utility};
use bp::fx::{Kind, Params, Slot};
use bp::grid::{BAR_W, BEAT_W};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::mcp::Reply;
use bp::project::{Aim, Automation, Clip, Curve, Fade, Fades, Node, Note, Project, Return, Row, SEND_COUNT, TICKS_PER_BEAT, Track, VELOCITY, beats};
use bp::wav::{Depth, Wav, Wave};
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{BLOCK, CORE_ROW, bounce, call, centre, core_layer, lane_rows, midi, pcm16};

const SONG: &str = "/swell/songs/song.json";
const WIDE: i32 = 1900;
const TALL: i32 = 1400;
const RAIL: i32 = 45;
const TEXT_SCALE: i32 = 2;
const CELL_GAP_MOST: i32 = 64;
const AWAY: (i32, i32) = (5, 700);
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(240);
const SWELL: &str = "SWELL";
const BOUNCE: &str = "BOUNCE";
const SILENT_NOTICE: &str = "SILENT";
const SWELL_DESC: &str = "Renders the clip through its track, keeps only its tail, reversed, rising into where the clip started";
const ROOMY_SPELLED: &str = "2 BEATS";
const SWELLED: &str = "swell";
const RISER: &str = "Riser";
const LEAD: &str = "Lead";
const DRY: &str = "Dry";
const OTHER: &str = "Other";
const RISE: &str = "rise";
const BEFORE: &str = "before";
const AFTER: &str = "after";
const BRIEF: &str = "a held lead";
const TONE: &str = "tone";
const ECHOED: &str = "echoed";
const SHORT: &str = "short";
const EXPORT_RATE: f64 = 48_000.0;
const SECONDS_PER_MINUTE: f64 = 60.0;
const CD_128: Pace = Pace { bpm: 128.0, rate: 44_100.0 };
const STUDIO_174: Pace = Pace { bpm: 174.0, rate: 48_000.0 };
const HIGH_137: Pace = Pace { bpm: 137.3, rate: 96_000.0 };
const STUDIO_120: Pace = Pace { bpm: 120.0, rate: 48_000.0 };
const SOURCE_SECONDS: f64 = 4.0;
const SHORT_SECONDS: f64 = 0.5;
const TONE_HZ: f64 = 220.0;
const TONE_LEVEL: f64 = 0.25;
const FULL_SCALE: f64 = 32_768.0;
const ROOMY: (i32, i32) = (16, 18);
const EARLIER: (i32, i32) = (8, 10);
const CRAMPED: (i32, i32) = (1, 3);
const AT_ZERO: (i32, i32) = (0, 2);
const NEIGHBOUR: (i32, i32) = (0, 2);
const TOUCHING: (i32, i32) = (2, 4);
const PRESSED: (i32, i32) = (3, 5);
const PRESSED_LONG: (i32, i32) = (3, 7);
const OVERLAPPING: (i32, i32) = (6, 9);
const ECHO_SPAN: (i32, i32) = (8, 12);
const SLOW_BPM: f64 = 60.0;
const FROZEN: (i32, i32) = (32, 34);
const FREEZE_ROW: usize = 0;
const FREEZE_STEPS: usize = 2;
const FREEZE_OFF: f32 = 0.25;
const FREEZE_ON: f32 = 0.75;
const FREEZE_FEEDBACK: f64 = 0.5;
const SWELL_TAIL_SECONDS: f64 = 30.0;
const ECHO_MS: f64 = 300.0;
const TONE_UNTIL: f64 = 1.5;
const CLICK_AT: f64 = 1.9;
const CLICK_FRAMES: usize = 48;
const CLICK_LEVEL: f64 = 0.5;
const CLICK_SLACK_SECONDS: f64 = 0.002;
const CLICK_ROOM_SECONDS: f64 = 0.05;
const LOOP: (i32, i32) = (4, 8);
const HELD_FROM: i32 = 4;
const HELD_BEATS: i32 = 24;
const NOTE_SPAN: (i32, i32) = (4, 8);
const LATER_NOTES: (i32, i32) = (12, 16);
const CORE_LEVEL: f64 = 0.5;
const PROCESSING_DB: f64 = -9.0;
const MASTER_GAIN: f32 = 0.5;
const GROUP_GAIN: f32 = 0.5;
const TRACK_GAIN: f32 = 0.6;
const TRACK_DELAY_MS: f32 = 12.0;
const SEND_LEVEL: f32 = 0.7;
const RETURN_ECHO_MS: f64 = 250.0;
const RETURN_FEEDBACK: f64 = 0.5;
const MOST_TRACKS: usize = 64;
const SILENCE: f32 = 1e-3;
const SILENT: f32 = 1e-6;
const LONGEST_RING_SECONDS: f64 = 0.3;
const PAST_START_SECONDS: f64 = 0.05;
const EXPORT_PAST_BEATS: i32 = 1;
const FADE_SECONDS: f64 = 0.005;
const FADE_CHECKED_SECONDS: f64 = 0.05;
const RATIO_FLOOR: f32 = 1e-3;
const RATIO_SLACK: f64 = 1e-3;
const ROUNDED: f64 = 1e-9;
const MAX_FRAMES: usize = 1_024;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SHOWN: usize = 4;

#[derive(Clone, Copy)]
struct Pace {
    bpm: f64,
    rate: f64,
}

impl Pace {
    fn frame(self, ticks: i32) -> usize {
        Transport { beat: 0.0, frame: 0, frames_per_beat: self.rate * SECONDS_PER_MINUTE / self.bpm }.frame_of(beats(ticks)) as usize
    }

    fn named(self) -> String {
        format!("{} bpm at {} Hz", self.bpm, self.rate)
    }
}

fn ticks(beat: i32) -> i32 {
    beat * TICKS_PER_BEAT
}

fn quantum(level: f64) -> i16 {
    (level * FULL_SCALE).round() as i16
}

fn sine(name: &str, seconds: f64) -> Wave {
    let frames = (SOURCE_SECONDS * EXPORT_RATE) as usize;
    let sung = (seconds * EXPORT_RATE) as usize;
    let pcm = (0..frames).map(|frame| if frame < sung { quantum(TONE_LEVEL * (TAU * TONE_HZ * frame as f64 / EXPORT_RATE).sin()) } else { 0 }).collect();
    Wave::sound(String::from(name), EXPORT_RATE, 1, Depth::Pcm16, pcm16(pcm))
}

fn tone() -> Wave {
    sine(TONE, SOURCE_SECONDS)
}

fn short() -> Wave {
    sine(SHORT, SHORT_SECONDS)
}

fn echoed() -> Wave {
    let frames = (SOURCE_SECONDS * EXPORT_RATE) as usize;
    let (tone_until, click) = ((TONE_UNTIL * EXPORT_RATE) as usize, (CLICK_AT * EXPORT_RATE) as usize);
    let pcm = (0..frames)
        .map(|frame| {
            let sung = if frame < tone_until { TONE_LEVEL * (TAU * TONE_HZ * frame as f64 / EXPORT_RATE).sin() } else { 0.0 };
            let away = frame.abs_diff(click);
            let struck = if away < CLICK_FRAMES { CLICK_LEVEL * (0.5 + 0.5 * (PI * away as f64 / CLICK_FRAMES as f64).cos()) } else { 0.0 };
            quantum(sung + struck)
        })
        .collect();
    Wave::sound(String::from(ECHOED), EXPORT_RATE, 1, Depth::Pcm16, pcm16(pcm))
}

fn reverb() -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Reverb(Reverb::DEFAULT), ..Slot::new(Kind::Reverb) })
}

fn echo() -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, feedback: 0.0, dry: 0.0, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn return_echo() -> Row {
    Row::Effect(Slot { params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: RETURN_ECHO_MS, time_r_ms: RETURN_ECHO_MS, feedback: RETURN_FEEDBACK, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn frozen_riser() -> Track {
    let delay = Row::Effect(Slot { wet: 1.0, params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, feedback: FREEZE_FEEDBACK, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) });
    let lane = Curve { aim: Aim::knob(FREEZE_ROW, "LOOP", "FREEZE"), lfo: None, steps: FREEZE_STEPS, nodes: vec![node(0, FREEZE_OFF), node(ticks(FROZEN.0 + 1), FREEZE_ON)] };
    Track { automation: Automation { curves: vec![lane], lfos: Vec::new() }, ..audio_track(RISER, vec![delay], vec![clip_of(TONE, RISE, FROZEN)]) }
}

fn utility(gain_db: f64) -> Row {
    Row::Effect(Slot { params: Params::Utility(Utility { gain_db, ..Utility::DEFAULT }), ..Slot::new(Kind::Utility) })
}

fn clip_of(wave: &str, label: &str, (from, until): (i32, i32)) -> Clip {
    Clip::audio(ticks(from), ticks(until - from), String::from(label), String::from(wave))
}

fn audio_track(name: &str, rack: Vec<Row>, clips: Vec<Clip>) -> Track {
    Track { name: String::from(name), rack, clips, ..Track::audio() }
}

fn riser(span: (i32, i32)) -> Track {
    audio_track(RISER, vec![reverb()], vec![clip_of(TONE, RISE, span)])
}

fn sustained() -> CoreParams {
    let mut patch = CoreParams::DEFAULT;
    patch.amp.sustain = 1.0;
    patch
}

fn notes(label: &str, (from, until): (i32, i32)) -> Clip {
    let note = Note { pitch: 60, start: 0.0, length: (until - from) as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    Clip { start: ticks(from), length: ticks(until - from), label: String::from(label), notes: vec![note], file: None }
}

fn held(name: &str) -> Track {
    let rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(CORE_LEVEL, sustained()))];
    Track { name: String::from(name), rack, clips: vec![notes(name, (HELD_FROM, HELD_FROM + HELD_BEATS))], ..Track::blank() }
}

fn ringing_lead(clips: Vec<Clip>) -> Track {
    let rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(CORE_LEVEL, sustained())), reverb()];
    Track { name: String::from(LEAD), rack, clips, ..Track::blank() }
}

fn member(track: Track) -> Track {
    Track { inside: true, ..track }
}

fn group(name: &str) -> Track {
    Track { name: String::from(name), gain: GROUP_GAIN, rack: vec![utility(PROCESSING_DB)], ..Track::group() }
}

fn node(tick: i32, travel: f32) -> Node {
    Node { tick, travel, bend: 0.0 }
}

fn curve(aim: Aim, from: f32, to: f32) -> Curve {
    Curve { aim, lfo: None, steps: 0, nodes: vec![node(0, from), node(ticks(LATER_NOTES.1), to)] }
}

fn song(bpm: f64, tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.bpm = bpm;
    for track in tracks {
        let (at, inside) = (project.tracks.len(), track.inside);
        assert!(project.add_track_outside(at, track), "wanted room for every track of the song");
        project.tracks[at].inside = inside;
    }
    project
}

fn crowded(count: usize) -> Project {
    let mut tracks = vec![riser(ROOMY)];
    tracks.extend((1..count).map(|_| Track::blank()));
    song(STUDIO_120.bpm, tracks)
}

fn document(project: &Project, waves: &[Wave], range: Option<(i32, i32)>) -> String {
    let mut document = project.to_json();
    if let Json::Object(fields) = &mut document {
        fields.push((String::from("waves"), Json::Array(waves.iter().map(Wave::to_json).collect())));
        if let Some((start, end)) = range {
            fields.push((String::from("loopStartBeat"), Json::Number(f64::from(start))));
            fields.push((String::from("loopEndBeat"), Json::Number(f64::from(end))));
        }
    }
    document.write()
}

fn open_text(text: &str) -> App {
    let mut app = App::new();
    app.draw(WIDE, TALL);
    let opened = app.opened(String::from(SONG), Some(text), None);
    assert_eq!(opened, Opened::Project, "wanted the song to open");
    painted(&mut app);
    app.take_requests();
    app
}

fn open(project: &Project, waves: &[Wave]) -> App {
    open_text(&document(project, waves, None))
}

fn open_looped(project: &Project, waves: &[Wave]) -> App {
    open_text(&document(project, waves, Some(LOOP)))
}

fn painted(app: &mut App) -> Vec<Fill> {
    app.draw(WIDE, TALL).to_vec()
}

fn spelled(text: &str, tone: Tone, scale: i32) -> Vec<Rect> {
    let mut list = DrawList::new();
    list.text(0, 0, text, tone, scale);
    list.fills().iter().map(|fill| fill.rect).collect()
}

fn written(fills: &[Fill], text: &str, tone: Tone, scale: i32) -> Vec<Rect> {
    let runs = spelled(text, tone, scale);
    let Some(&anchor) = runs.first() else {
        return Vec::new();
    };
    let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == tone).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
    let mut found: Vec<Rect> = inked
        .iter()
        .filter(|&&(_, _, w, h)| (w, h) == (anchor.w, anchor.h))
        .filter(|&&(x, y, _, _)| runs.iter().all(|run| inked.contains(&(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h))))
        .map(|&(x, y, _, _)| Rect::new(x - anchor.x, y - anchor.y, font::width(text, scale), font::GLYPH_H * scale))
        .collect();
    found.sort_by_key(|rect| (rect.y, rect.x));
    found
}

fn shown(fills: &[Fill], text: &str, tone: Tone, scale: i32) -> bool {
    !written(fills, text, tone, scale).is_empty()
}

fn said<'a>(fills: &[Fill], desc: &'a str) -> Vec<&'a str> {
    desc.split(' ').filter(|word| shown(fills, word, Tone::Ink75, LABEL_SCALE)).collect()
}

fn header_word(app: &mut App, word: &str) -> Option<Rect> {
    written(&painted(app), word, Tone::Ink100, TEXT_SCALE).into_iter().find(|rect| rect.y < RAIL)
}

fn park(app: &mut App) {
    app.event(Event::Move { x: AWAY.0, y: AWAY.1 });
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    park(app);
}

fn press(app: &mut App, rect: Rect) {
    click(app, centre(rect));
}

fn press_word(app: &mut App, word: &str) {
    let cell = header_word(app, word).unwrap_or_else(|| panic!("wanted {word} in the header"));
    press(app, cell);
}

fn hovered(app: &mut App, rect: Rect) -> Vec<Fill> {
    let (x, y) = centre(rect);
    app.event(Event::Move { x, y });
    painted(app)
}

fn command(app: &mut App, letter: char, shift: bool) {
    app.event(Event::Key { key: Key::Char(letter), shift, command: true, repeat: false });
}

fn escape(app: &mut App) {
    app.event(Event::Key { key: Key::Escape, shift: false, command: false, repeat: false });
}

fn clip_point(app: &mut App, track: usize, clip: &Clip) -> (i32, i32) {
    let rows = lane_rows(&painted(app));
    let row = *rows.get(track).unwrap_or_else(|| panic!("wanted a lane row for tracks/{track}, found {} rows", rows.len()));
    let x = row.x - BAR_W + (beats(clip.start + clip.length / 2) * BEAT_W).round() as i32;
    (x, row.y + row.h / 2)
}

fn picked(app: &mut App) -> Vec<String> {
    let reply = call(app, "read", r#"{"path":"selectedClips"}"#);
    json::parse(&reply.text).and_then(|value| value.as_array().map(|list| list.iter().filter_map(|item| item.as_str().map(String::from)).collect())).unwrap_or_default()
}

fn path(track: usize, index: usize) -> String {
    format!("tracks/{track}/clips/{index}")
}

fn pick(app: &mut App, project: &Project, track: usize, index: usize) {
    let point = clip_point(app, track, &project.tracks[track].clips[index]);
    click(app, point);
    assert_eq!(picked(app), vec![path(track, index)], "wanted a press on {} to pick it alone", path(track, index));
}

fn pick_too(app: &mut App, project: &Project, track: usize, index: usize) {
    let point = clip_point(app, track, &project.tracks[track].clips[index]);
    app.event(Event::Modifiers { shift: true, command: false });
    click(app, point);
    app.event(Event::Modifiers { shift: false, command: false });
}

fn landed(app: &mut App, done: impl Fn(&Project) -> bool) -> Project {
    let started = Instant::now();
    loop {
        app.tick(TICK);
        let remembered = app.take_requests().into_iter().filter_map(|request| if let Request::Remember { json } = request { Some(json) } else { None }).next_back();
        let project = remembered.and_then(|text| json::parse(&text)).and_then(|session| session.get("project").and_then(Project::from_json));
        if let Some(project) = project.filter(|project| done(project)) {
            return project;
        }
        assert!(started.elapsed() < PATIENCE, "wanted the swell landed within {PATIENCE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn swelled_away(app: &mut App, project: &Project, track: usize, index: usize) -> Project {
    let clip = &project.tracks[track].clips[index];
    let (start, end) = (clip.start, clip.end());
    landed(app, |landed| landed.tracks.get(track).is_some_and(|owner| !owner.clips.iter().any(|clip| clip.start == start && clip.end() == end)))
}

struct Saved {
    project: Project,
    waves: Vec<Arc<Wave>>,
    document: Json,
}

impl Saved {
    fn wave(&self, name: &str) -> Arc<Wave> {
        self.waves.iter().find(|wave| wave.name == name).cloned().unwrap_or_else(|| panic!("wanted {name} in the saved song's waves, found {:?}", self.waves.iter().map(|wave| wave.name.clone()).collect::<Vec<String>>()))
    }

    fn swell(&self, track: usize, at: i32) -> (Clip, Arc<Wave>) {
        let owner = &self.project.tracks[track];
        let clip = owner.clips.iter().find(|clip| clip.end() == at).cloned().unwrap_or_else(|| panic!("wanted a swell clip on tracks/{track} ending on tick {at}, found clips at {:?}", owner.clips.iter().map(|clip| (clip.start, clip.end())).collect::<Vec<(i32, i32)>>()));
        let name = clip.file.as_ref().map(|file| file.name.clone()).expect("wanted the swell clip to play a wave");
        let wave = self.wave(&name);
        (clip, wave)
    }
}

fn saved(app: &mut App) -> Saved {
    command(app, 's', false);
    let text = app
        .take_requests()
        .into_iter()
        .find_map(|request| match request {
            Request::Write { json, .. } | Request::SaveAs { json, .. } => Some(json),
            _ => None,
        })
        .expect("wanted the song offered for saving after Cmd+S");
    let document = json::parse(&text).expect("wanted the saved song to parse");
    let project = Project::from_json(&document).expect("wanted the saved song to read");
    let waves = document.get("waves").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(Wave::from_json).map(Arc::new).collect();
    Saved { project, waves, document }
}

fn press_swell(app: &mut App, project: &Project, track: usize, index: usize) -> Saved {
    pick(app, project, track, index);
    press_word(app, SWELL);
    swelled_away(app, project, track, index);
    saved(app)
}

fn asked(app: &mut App, args: &str) -> Reply {
    call(app, "swell", args)
}

fn alone(project: &Project, track: usize, index: usize) -> Project {
    let mut alone = project.clone();
    alone.master = Return::DEFAULT;
    for (at, other) in alone.tracks.iter_mut().enumerate() {
        other.solo = at == track;
        other.sends = [0.0; SEND_COUNT];
        other.automation.curves.retain(|curve| !matches!(curve.aim, Aim::Send(_)));
    }
    if let Some(group) = project.group_of(track) {
        let group = &mut alone.tracks[group];
        (group.gain, group.delay_ms, group.mute, group.automation) = (1.0, 0.0, false, Automation::NONE);
        group.rack.clear();
    }
    let owner = &mut alone.tracks[track];
    owner.clips = vec![project.tracks[track].clips[index].clone()];
    (owner.mute, owner.gain, owner.delay_ms, owner.follows) = (false, 1.0, 0.0, None);
    owner.automation.curves.retain(|curve| !matches!(curve.aim, Aim::Gain | Aim::Send(_)));
    owner.automation.lfos.retain(|lfo| !matches!(lfo.aim, Aim::Gain | Aim::Send(_)));
    alone
}

fn span_of(clip: &Clip) -> (i32, i32) {
    (clip.start, clip.end())
}

fn rang(project: &Project, waves: &[Arc<Wave>], span: (i32, i32)) -> Wave {
    let bytes = bounce(project, waves, span, Tail::Swell).expect("wanted the clip rendered with its swell tail");
    Wave::parse(String::from("rang"), String::new(), &bytes).expect("wanted the render to read as a wave")
}

fn rang_alone(project: &Project, waves: &[Arc<Wave>], track: usize, index: usize) -> Wave {
    rang(&alone(project, track, index), waves, span_of(&project.tracks[track].clips[index]))
}

fn sounding_frames(wave: &Wave) -> usize {
    wave.samples.iter().rposition(|sample| sample.abs() > SILENCE).map_or(0, |at| at / wave.channels + 1)
}

fn cut_frame(bpm: f64, (start, end): (i32, i32)) -> usize {
    Transport::through(beats(start), 0, EXPORT_RATE * SECONDS_PER_MINUTE / bpm).frame_of(beats(end)) as usize
}

fn turned(rang: &Wave, bpm: f64, span: (i32, i32)) -> Vec<f32> {
    let channels = rang.channels;
    let sounding = sounding_frames(rang);
    let cut = cut_frame(bpm, span).min(sounding);
    rang.samples[cut * channels..sounding * channels].chunks(channels).rev().flatten().copied().collect()
}

fn backwards_tail(project: &Project, waves: &[Arc<Wave>], track: usize, index: usize) -> Vec<f32> {
    turned(&rang_alone(project, waves, track, index), project.bpm, span_of(&project.tracks[track].clips[index]))
}

fn source(waves: &[Wave]) -> Vec<Arc<Wave>> {
    waves.iter().map(|wave| Arc::new(Wave::sound(wave.name.clone(), wave.rate, wave.channels, wave.depth, wave.samples.clone()))).collect()
}

fn heard(project: &Project, waves: &[Arc<Wave>], rate: f64, frames: usize) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = Audio::open(rate, MAX_FRAMES, support::inline());
    renderer.patient();
    audio.sync(project, None, &[], waves);
    audio.play(0.0);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut out = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
    while out[0].len() < frames {
        let n = BLOCK.min(frames - out[0].len());
        renderer.render(&mut l[..n], &mut r[..n]);
        out[0].extend_from_slice(&l[..n]);
        out[1].extend_from_slice(&r[..n]);
    }
    out
}

fn loudness(heard: &[Vec<f32>; 2], frame: usize) -> f32 {
    heard[0][frame].abs().max(heard[1][frame].abs())
}

fn last_sounding(heard: &[Vec<f32>; 2]) -> Option<usize> {
    (0..heard[0].len()).rev().find(|&frame| loudness(heard, frame) > SILENT)
}

fn wave_seconds(clip: &Clip, bpm: f64) -> f64 {
    clip.file.as_ref().map_or(f64::NAN, |file| file.head + beats(clip.length) * SECONDS_PER_MINUTE / bpm)
}

fn tick_seconds(bpm: f64) -> f64 {
    SECONDS_PER_MINUTE / bpm / f64::from(TICKS_PER_BEAT)
}

fn beat_seconds(beat: i32, bpm: f64) -> f64 {
    f64::from(beat) * SECONDS_PER_MINUTE / bpm
}

fn rising(from: f64) -> Fades {
    Fades { rise: Some(Fade { from, to: from + FADE_SECONDS, bend: 0.0, floor: 0.0 }), fall: None }
}

fn faded_in_from(fades: Fades, from: f64) -> bool {
    matches!(fades, Fades { rise: Some(Fade { from: start, to, bend, floor }), fall: None } if (start - from).abs() < ROUNDED && (to - start - FADE_SECONDS).abs() < ROUNDED && bend == 0.0 && floor == 0.0)
}

fn spans(track: &Track) -> Vec<(i32, i32)> {
    track.clips.iter().map(span_of).collect()
}

fn rises_in_a_straight_line(swelled: &Saved, track: usize, clip: &Clip, what: &str) {
    let mut lone = swelled.project.clone();
    lone.tracks[track].clips = vec![clip.clone()];
    let mut unfaded = lone.clone();
    if let Some(file) = &mut unfaded.tracks[track].clips[0].file {
        file.fades = Fades::NONE;
    }
    let start = STUDIO_120.frame(clip.start);
    let checked = start + (FADE_CHECKED_SECONDS * EXPORT_RATE) as usize;
    let faded = heard(&lone, &swelled.waves, EXPORT_RATE, checked);
    let plain = heard(&unfaded, &swelled.waves, EXPORT_RATE, checked);
    let ramp = (FADE_SECONDS * EXPORT_RATE) as usize;
    assert!(loudness(&faded, start) <= SILENT, "wanted the swell {what} silent on its first frame, {start}, under the fade, got {}", loudness(&faded, start));
    for channel in 0..2 {
        let off = (0..ramp).filter(|&frame| plain[channel][start + frame].abs() > RATIO_FLOOR).map(|frame| (frame, f64::from(faded[channel][start + frame] / plain[channel][start + frame]), frame as f64 / ramp as f64)).find(|&(_, got, wanted)| (got - wanted).abs() > 1.0 / ramp as f64 + RATIO_SLACK);
        assert!(off.is_none(), "wanted the swell {what} to rise in a straight line over its first {ramp} frames, as (frame, gain, wanted) {off:?}");
        let after = (start + ramp + 1..checked).find(|&frame| faded[channel][frame].to_bits() != plain[channel][frame].to_bits());
        assert!(after.is_none(), "wanted the swell {what} untouched after its 5 ms fade, frame {after:?} differs");
    }
}

fn unchanged_by(app: &mut App, before: &Saved, args: &str, reason: &str, what: &str) {
    let reply = asked(app, args);
    assert!(reply.failed, "wanted swell refused for {what}, got {}", reply.text);
    assert!(reply.text.contains(reason), "wanted the refusal for {what} to say {reason:?}, got {}", reply.text);
    let after = saved(app);
    assert_eq!(after.project.tracks, before.project.tracks, "wanted the refused swell for {what} to leave every track as it was");
}

#[test]
fn swell_shows_only_while_one_clip_with_room_before_it_is_picked() {
    let song = song(STUDIO_120.bpm, vec![audio_track(RISER, vec![reverb()], vec![clip_of(TONE, BEFORE, EARLIER), clip_of(TONE, RISE, ROOMY)])]);
    let mut app = open(&song, &[tone()]);
    assert!(header_word(&mut app, SWELL).is_none(), "wanted no SWELL with no clip picked");
    pick(&mut app, &song, 0, 1);
    assert!(header_word(&mut app, SWELL).is_some(), "wanted SWELL with one clip picked that has room before it");
    pick_too(&mut app, &song, 0, 0);
    assert_eq!(picked(&mut app), vec![path(0, 1), path(0, 0)], "wanted both clips picked after a SHIFT-press on the first");
    assert!(header_word(&mut app, SWELL).is_none(), "wanted SWELL gone with two clips picked, as it swells one");
    escape(&mut app);
    assert!(header_word(&mut app, SWELL).is_none(), "wanted SWELL gone once Escape dropped the picks");
    pick(&mut app, &song, 0, 0);
    assert!(header_word(&mut app, SWELL).is_some(), "wanted SWELL back with the other clip picked alone, an audio track's clips each swelling on their own");
}

#[test]
fn swell_sits_right_after_bounce_when_both_show_and_needs_no_loop() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY), Track::blank()]);
    let mut looped = open_looped(&song, &[tone()]);
    assert!(header_word(&mut looped, BOUNCE).is_some() && header_word(&mut looped, SWELL).is_none(), "wanted BOUNCE alone with a loop set and no clip picked");
    pick(&mut looped, &song, 0, 0);
    let (Some(bounce), Some(swell)) = (header_word(&mut looped, BOUNCE), header_word(&mut looped, SWELL)) else {
        panic!("wanted BOUNCE and SWELL both in the header with a loop set and a clip picked");
    };
    let gap = swell.x - (bounce.x + bounce.w);
    assert!(swell.y == bounce.y && gap > 0 && gap < CELL_GAP_MOST, "wanted SWELL's word right after BOUNCE's, in the next cell, got {gap} px between them");
    let mut plain = open(&song, &[tone()]);
    pick(&mut plain, &song, 0, 0);
    assert!(header_word(&mut plain, SWELL).is_some(), "wanted SWELL with a clip picked and no loop or time selection");
    assert!(header_word(&mut plain, BOUNCE).is_none(), "wanted no BOUNCE with no loop or time selection, though SWELL shows");
}

#[test]
fn a_clip_at_beat_0_is_not_offered_and_the_tool_refuses_it() {
    let song = song(STUDIO_120.bpm, vec![riser(AT_ZERO)]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    pick(&mut app, &song, 0, 0);
    assert!(header_word(&mut app, SWELL).is_none(), "wanted no SWELL for a clip at beat 0, leaving no room before it");
    unchanged_by(&mut app, &before, "{}", "starts at beat 0", "the picked clip at beat 0");
    unchanged_by(&mut app, &before, r#"{"clip":"tracks/0/clips/0"}"#, "starts at beat 0", "a clip at beat 0 named by path");
}

#[test]
fn a_clip_whose_earlier_neighbour_reaches_its_start_is_not_offered_and_the_tool_refuses_it() {
    let song = song(STUDIO_120.bpm, vec![audio_track(RISER, vec![reverb()], vec![clip_of(TONE, BEFORE, NEIGHBOUR), clip_of(TONE, RISE, TOUCHING)])]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    pick(&mut app, &song, 0, 1);
    assert!(header_word(&mut app, SWELL).is_none(), "wanted no SWELL for a clip the one before it reaches, leaving no room before it");
    unchanged_by(&mut app, &before, "{}", "has a clip before it reaching its start", "the picked clip with no room after its neighbour");
    unchanged_by(&mut app, &before, r#"{"clip":"tracks/0/clips/1"}"#, "has a clip before it reaching its start", "that clip named by path");
}

#[test]
fn a_midi_clip_sharing_its_track_is_not_offered_and_the_tool_refuses_it() {
    let song = song(STUDIO_120.bpm, vec![ringing_lead(vec![notes(BEFORE, NOTE_SPAN), notes(RISE, LATER_NOTES)])]);
    let mut app = open(&song, &[]);
    let before = saved(&mut app);
    for index in 0..2 {
        pick(&mut app, &song, 0, index);
        assert!(header_word(&mut app, SWELL).is_none(), "wanted no SWELL for {}, a MIDI clip sharing its track, which swell turns into audio", path(0, index));
        unchanged_by(&mut app, &before, "{}", "is a MIDI track holding other clips", &format!("the picked MIDI clip {}", path(0, index)));
        unchanged_by(&mut app, &before, &format!(r#"{{"clip":"{}"}}"#, path(0, index)), "is a MIDI track holding other clips", &format!("{} named by path", path(0, index)));
    }
}

#[test]
fn the_tool_refuses_no_single_pick_a_missing_track_or_clip_and_a_bad_path() {
    let song = song(STUDIO_120.bpm, vec![audio_track(RISER, vec![reverb()], vec![clip_of(TONE, BEFORE, EARLIER), clip_of(TONE, RISE, ROOMY)])]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    unchanged_by(&mut app, &before, "{}", "one selected clip", "no clip picked and none named");
    pick(&mut app, &song, 0, 0);
    pick_too(&mut app, &song, 0, 1);
    unchanged_by(&mut app, &before, "{}", "one selected clip", "two clips picked and none named");
    unchanged_by(&mut app, &before, r#"{"clip":"tracks/3/clips/0"}"#, "There is no tracks/3", "a track past the last");
    unchanged_by(&mut app, &before, r#"{"clip":"tracks/0/clips/2"}"#, "There is no tracks/0/clips/2", "a clip past the track's last");
    unchanged_by(&mut app, &before, r#"{"clip":"Riser"}"#, "clip path", "a clip that is not a path");
    unchanged_by(&mut app, &before, r#"{"clip":3}"#, "clip path", "a clip that is a number");
}

#[test]
fn hovering_swell_names_the_clips_length_and_draws_no_line_on_what_it_does() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    pick(&mut app, &song, 0, 0);
    let cell = header_word(&mut app, SWELL).expect("wanted SWELL in the header with a clip picked");
    let fills = hovered(&mut app, cell);
    assert!(shown(&fills, SWELL, Tone::Ink50, READOUT_SCALE), "wanted the readout headed SWELL");
    assert!(shown(&fills, ROOMY_SPELLED, Tone::Ink75, READOUT_SCALE), "wanted the readout to name the picked clip's length, {ROOMY_SPELLED}");
    let drawn = said(&fills, SWELL_DESC);
    assert!(drawn.is_empty(), "wanted the readout to draw no line on what SWELL does, got the words {drawn:?}");
}

fn lands_on_the_clips_start(pace: Pace) {
    let song = song(pace.bpm, vec![riser(ROOMY)]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let start = ticks(ROOMY.0);
    let (clip, wave) = swelled.swell(0, start);
    assert_eq!(clip.end(), start, "wanted the swell at {} to end on its clip's start, beat {}", pace.named(), ROOMY.0);
    let seconds = wave_seconds(&clip, pace.bpm);
    assert!((seconds - wave.seconds()).abs() < ROUNDED, "wanted the swell's last sample on its clip's end at {}: the clip reaches {seconds} s into a wave {} s long", pace.named(), wave.seconds());
    assert!(wave.samples == backwards_tail(&song, &source(&waves), 0, 0), "wanted the swell at {} to be exactly the ring after beat {} turned back to front, cut on the frame the grid rule gives", pace.named(), ROOMY.1);
    let on = pace.frame(start);
    let heard = heard(&swelled.project, &swelled.waves, pace.rate, on + (PAST_START_SECONDS * pace.rate) as usize);
    let last = last_sounding(&heard);
    assert_eq!(last, Some(on - 1), "wanted the swell at {} heard up to the frame before beat {}'s, frame {}, and silent from frame {on}; its last sound was at frame {last:?}", pace.named(), ROOMY.0, on - 1);
}

#[test]
fn the_swell_lands_its_last_sample_on_the_clips_start_at_128_bpm_and_44_1_khz() {
    lands_on_the_clips_start(CD_128);
}

#[test]
fn the_swell_lands_its_last_sample_on_the_clips_start_at_174_bpm_and_48_khz() {
    lands_on_the_clips_start(STUDIO_174);
}

#[test]
fn the_swell_lands_its_last_sample_on_the_clips_start_at_137_3_bpm_and_96_khz() {
    lands_on_the_clips_start(HIGH_137);
}

#[test]
fn swell_turns_the_reverbs_ring_after_the_clip_back_to_front_rendered_with_the_track_alone() {
    let song = song(STUDIO_120.bpm, vec![held(LEAD), riser(ROOMY)]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let before = saved(&mut app);
    let swelled = press_swell(&mut app, &song, 1, 0);
    let (_, wave) = swelled.swell(1, ticks(ROOMY.0));
    let wanted = backwards_tail(&song, &source(&waves), 1, 0);
    let span = span_of(&song.tracks[1].clips[0]);
    let mixed = bounce(&song, &source(&waves), span, Tail::Rings).expect("wanted the whole song rendered over the clip");
    let lone = bounce(&alone(&song, 1, 0), &source(&waves), span, Tail::Rings).expect("wanted the track rendered alone over its clip");
    assert!(mixed != lone, "wanted the lead heard under the clip and its ring, so the test can tell");
    assert!(wanted.len() as f64 / 2.0 / EXPORT_RATE > LONGEST_RING_SECONDS, "wanted the reverb to ring past {LONGEST_RING_SECONDS} s after the clip, so the test can tell, got {} frames", wanted.len() / 2);
    assert!(wave.samples == wanted, "wanted the swell to be exactly what the reverb rings after the clip, rendered with the track alone, back to front: {} samples against {}", wave.samples.len(), wanted.len());
    assert_eq!(swelled.project.tracks[0], before.project.tracks[0], "wanted the lead left as it was");
}

fn echo_song() -> Project {
    song(STUDIO_120.bpm, vec![audio_track(RISER, vec![echo()], vec![clip_of(ECHOED, RISE, ECHO_SPAN)])])
}

#[test]
fn a_delays_echo_heard_after_the_clip_lands_as_long_before_it() {
    let (song, waves) = (echo_song(), [echoed()]);
    let mut app = open(&song, &waves);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (start, end) = (ticks(ECHO_SPAN.0), ticks(ECHO_SPAN.1));
    let (_, wave) = swelled.swell(0, start);
    assert!(wave.samples == backwards_tail(&song, &source(&waves), 0, 0), "wanted the swell to be exactly the delay's output after the clip, back to front");
    let clip_seconds = |at: i32| beats(at) * SECONDS_PER_MINUTE / STUDIO_120.bpm;
    let after_end = clip_seconds(start) + CLICK_AT + ECHO_MS / 1000.0 - clip_seconds(end);
    let wanted = ((clip_seconds(start) - after_end) * EXPORT_RATE).round() as usize;
    let heard = heard(&swelled.project, &swelled.waves, EXPORT_RATE, STUDIO_120.frame(start));
    let loudest = (0..heard[0].len()).max_by(|&a, &b| loudness(&heard, a).total_cmp(&loudness(&heard, b))).unwrap_or(0);
    let slack = (CLICK_SLACK_SECONDS * EXPORT_RATE) as usize;
    assert!(loudest.abs_diff(wanted) <= slack, "wanted the click's echo, heard {after_end} s after the clip's end, to sound {after_end} s before its start, at frame {wanted} within {slack}, heard it loudest at frame {loudest}");
}

#[test]
fn none_of_the_clips_own_sound_survives_the_swell() {
    let (song, waves) = (echo_song(), [echoed()]);
    let mut app = open(&song, &waves);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (clip, wave) = swelled.swell(0, ticks(ECHO_SPAN.0));
    assert_eq!(spans(&swelled.project.tracks[0]), vec![span_of(&clip)], "wanted the clip's body gone, the swell the track's one clip");
    assert!(clip.file.as_ref().is_some_and(|file| file.name != ECHOED), "wanted the swell to play its own wave, not the clip's {ECHOED}");
    let rang = rang_alone(&song, &source(&waves), 0, 0);
    let cut = cut_frame(song.bpm, (ticks(ECHO_SPAN.0), ticks(ECHO_SPAN.1)));
    let during = rang.samples[..cut * rang.channels].iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
    assert!(f64::from(during) > TONE_LEVEL / 2.0, "wanted the tone's echo loud during the clip, so the test can tell, got a peak of {during}");
    assert_eq!(wave.frames(), sounding_frames(&rang) - cut, "wanted the swell to hold only the frames rung from the clip's end, frame {cut} of the render, to its last sound");
    assert!(wave.samples == backwards_tail(&song, &source(&waves), 0, 0), "wanted the swell to be exactly the delay's output after the clip, back to front");
    let loudness_at = |frame: usize| (0..wave.channels).map(|channel| wave.samples[frame * wave.channels + channel].abs()).fold(0.0f32, f32::max);
    let peak = (0..wave.frames()).max_by(|&a, &b| loudness_at(a).total_cmp(&loudness_at(b))).unwrap_or(0);
    let room = (CLICK_ROOM_SECONDS * EXPORT_RATE) as usize;
    let stray = (0..wave.frames()).filter(|frame| frame.abs_diff(peak) > room).find(|&frame| (0..wave.channels).any(|channel| wave.samples[frame * wave.channels + channel].abs() > SILENCE));
    assert!(stray.is_none(), "wanted nothing in the swell but the click's echo, within {CLICK_ROOM_SECONDS} s of frame {peak}; the tone heard during the clip sounded at swell frame {stray:?}");
}

#[test]
fn a_swell_with_room_before_it_keeps_its_whole_wave_with_a_5_ms_fade_in_and_no_grid_snap() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (clip, wave) = swelled.swell(0, ticks(ROOMY.0));
    let file = clip.file.clone().expect("wanted the swell clip to play a wave");
    let tick = tick_seconds(STUDIO_120.bpm);
    let reach = (wave.seconds() / tick).ceil() as i32;
    assert!(clip.start > 0 && clip.end() == ticks(ROOMY.0), "wanted the swell after beat 0, ending on beat {}, got ticks {} to {}", ROOMY.0, clip.start, clip.end());
    assert!(file.head <= 0.0 && file.head > -tick, "wanted the clip to start within one tick before the wave's first sample, so all of it plays, not snapped to a grid line; head {} s against a tick of {tick} s", file.head);
    assert_eq!(clip.start, ticks(ROOMY.0) - reach, "wanted the clip {reach} ticks long, just enough for the {} s wave", wave.seconds());
    assert_eq!(file.fades, rising(0.0), "wanted a straight 5 ms fade-in over the wave's first sound, and no fade-out");
}

#[test]
fn a_swell_reaching_before_beat_0_is_cut_to_start_there_with_a_5_ms_fade_in() {
    let song = song(STUDIO_120.bpm, vec![riser(CRAMPED)]);
    let mut app = open(&song, &[tone()]);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (clip, wave) = swelled.swell(0, ticks(CRAMPED.0));
    let file = clip.file.clone().expect("wanted the swell clip to play a wave");
    let start_seconds = beat_seconds(CRAMPED.0, STUDIO_120.bpm);
    assert!(wave.seconds() > start_seconds, "wanted the reverb's ring longer than the {start_seconds} s before the clip, so the test can tell, got {} s", wave.seconds());
    assert_eq!(span_of(&clip), (0, ticks(CRAMPED.0)), "wanted the swell cut to start at beat 0 and end on beat {}", CRAMPED.0);
    assert!((file.head - (wave.seconds() - start_seconds)).abs() < ROUNDED, "wanted the clip to play the wave's last {start_seconds} s, head {} s into {} s", file.head, wave.seconds());
    assert!(faded_in_from(file.fades, file.head), "wanted a straight 5 ms fade-in from where the clip cuts in, {} s, and no fade-out, got {:?}", file.head, file.fades);
    rises_in_a_straight_line(&swelled, 0, &clip, "cut at beat 0");
}

#[test]
fn a_swell_reaching_back_past_the_clip_before_it_is_cut_at_that_clips_end_with_a_5_ms_fade_in() {
    let song = song(STUDIO_120.bpm, vec![audio_track(RISER, vec![reverb()], vec![clip_of(TONE, BEFORE, NEIGHBOUR), clip_of(TONE, RISE, PRESSED)])]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let before = saved(&mut app);
    let swelled = press_swell(&mut app, &song, 0, 1);
    let (clip, wave) = swelled.swell(0, ticks(PRESSED.0));
    let file = clip.file.clone().expect("wanted the swell clip to play a wave");
    let room_seconds = beat_seconds(PRESSED.0 - NEIGHBOUR.1, STUDIO_120.bpm);
    assert!(wave.seconds() > room_seconds, "wanted the reverb's ring longer than the {room_seconds} s between the clips, so the test can tell, got {} s", wave.seconds());
    assert_eq!(spans(&swelled.project.tracks[0]), vec![span_of(&song.tracks[0].clips[0]), (ticks(NEIGHBOUR.1), ticks(PRESSED.0))], "wanted the clip before kept as it was and the swell cut to start where it ends, beat {}, ending on beat {}", NEIGHBOUR.1, PRESSED.0);
    assert_eq!(swelled.project.tracks[0].clips[0], before.project.tracks[0].clips[0], "wanted the clip before untouched");
    assert!((file.head - (wave.seconds() - room_seconds)).abs() < ROUNDED, "wanted the clip to play the wave's last {room_seconds} s, head {} s into {} s", file.head, wave.seconds());
    assert!(faded_in_from(file.fades, file.head), "wanted a straight 5 ms fade-in from where the clip cuts in, {} s, and no fade-out, got {:?}", file.head, file.fades);
    assert!(wave.samples == backwards_tail(&song, &source(&waves), 0, 1), "wanted the swell to be the pressed clip's ring alone, back to front");
    rises_in_a_straight_line(&swelled, 0, &clip, "cut at the clip before it");
}

#[test]
fn swell_renders_the_clip_without_the_tracks_other_clips_and_keeps_them_in_place() {
    let clips = vec![clip_of(TONE, BEFORE, NEIGHBOUR), clip_of(TONE, RISE, PRESSED_LONG), clip_of(TONE, AFTER, OVERLAPPING)];
    let song = song(STUDIO_120.bpm, vec![audio_track(RISER, vec![reverb()], clips)]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let before = saved(&mut app);
    let swelled = press_swell(&mut app, &song, 0, 1);
    let (_, wave) = swelled.swell(0, ticks(PRESSED_LONG.0));
    let span = span_of(&song.tracks[0].clips[1]);
    let mut together = alone(&song, 0, 1);
    together.tracks[0].clips = song.tracks[0].clips.clone();
    let together = turned(&rang(&together, &source(&waves), span), song.bpm, span);
    let wanted = backwards_tail(&song, &source(&waves), 0, 1);
    assert!(together != wanted, "wanted the clip starting inside the pressed one heard over its ring, so the test can tell");
    assert!(wave.samples == wanted, "wanted the swell rendered from the pressed clip alone, the track's other clips left out");
    let kept: Vec<&Clip> = swelled.project.tracks[0].clips.iter().filter(|clip| clip.label != RISE).collect();
    assert_eq!(kept, vec![&before.project.tracks[0].clips[0], &before.project.tracks[0].clips[2]], "wanted the clips before and after kept on the track as they were");
}

#[test]
fn live_playback_of_a_swell_matches_its_export_sample_for_sample() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let span = (0, ticks(ROOMY.0 + EXPORT_PAST_BEATS));
    let bytes = bounce(&swelled.project, &swelled.waves, span, Tail::Cut).expect("wanted the swelled song exported");
    let file = bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
    let live = heard(&swelled.project, &swelled.waves, EXPORT_RATE, file.len());
    let mut written = Wav::new(file.len());
    written.append(&live[0], &live[1]);
    let written = written.finish();
    let parted: Vec<(usize, [u8; BYTES_PER_FRAME], [u8; BYTES_PER_FRAME])> = written[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.iter().zip(file).enumerate().filter(|(_, (live, exported))| live != exported).map(|(frame, (live, exported))| (frame, *live, *exported)).collect();
    let sounding = live.iter().flatten().any(|sample| sample.abs() > SILENCE);
    assert!(sounding, "wanted the swell heard in the render");
    assert!(parted.is_empty(), "wanted live playback of the swell to match its export, sample for sample; {} of {} frames apart, the first as (frame, live bytes, exported bytes) {:?}", parted.len(), file.len(), &parted[..parted.len().min(SHOWN)]);
}

#[test]
fn swell_turns_a_midi_track_into_audio_with_its_rack_cleared_keeping_its_name_mix_and_mix_lanes() {
    let mut sends = [0.0; SEND_COUNT];
    sends[0] = SEND_LEVEL;
    let lanes = vec![curve(Aim::Gain, 0.4, 0.9), curve(Aim::Send(0), 0.2, 0.6), curve(Aim::knob(CORE_ROW, "OSC 1", "LEVEL"), 0.3, 1.0)];
    let lead = Track { brief: String::from(BRIEF), solo: true, mute: true, gain: TRACK_GAIN, delay_ms: TRACK_DELAY_MS, sends, automation: Automation { curves: lanes.clone(), lfos: Vec::new() }, ..ringing_lead(vec![notes(RISE, NOTE_SPAN)]) };
    let mut song = song(STUDIO_120.bpm, vec![lead, held(OTHER)]);
    song.sends[0] = Return { rack: vec![return_echo()], ..Return::DEFAULT };
    let mut app = open(&song, &[]);
    let before = saved(&mut app);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let track = &swelled.project.tracks[0];
    assert!(track.audio && !track.group, "wanted the swelled MIDI track turned into audio, got {}", track.kind());
    assert!(track.rack.is_empty(), "wanted the rack cleared, its sound baked into the swell, got {:?}", track.rack);
    assert_eq!((track.name.as_str(), track.brief.as_str()), (LEAD, BRIEF), "wanted the track's name and brief kept");
    assert_eq!((track.solo, track.mute, track.gain, track.delay_ms, track.sends), (true, true, TRACK_GAIN, TRACK_DELAY_MS, sends), "wanted the track's solo, mute, gain, delay and sends kept");
    let aims: Vec<Aim> = track.automation.curves.iter().map(|curve| curve.aim.clone()).collect();
    assert_eq!(aims, vec![Aim::Gain, Aim::Send(0)], "wanted the gain and send lanes kept and the rack's lanes gone with it");
    let (clip, wave) = swelled.swell(0, ticks(NOTE_SPAN.0));
    assert_eq!(spans(track), vec![span_of(&clip)], "wanted the MIDI clip gone and the swell the track's one clip");
    assert!(clip.notes.is_empty() && clip.label == RISE, "wanted the swell an audio clip keeping the clip's label {RISE}, got label {} with {} notes", clip.label, clip.notes.len());
    assert_eq!(wave.name, format!("{LEAD} {SWELLED}"), "wanted the swell's wave named for its track");
    assert_eq!((wave.channels, wave.rate, wave.path.as_deref()), (2, EXPORT_RATE, None), "wanted a stereo 48 kHz wave held in the song, with no file behind it");
    let wanted = backwards_tail(&song, &[], 0, 0);
    assert!(!wanted.is_empty() && wave.samples == wanted, "wanted the swell rendered unmuted through the track's instrument, rack and rack lanes, without its fader, delay, sends or mix lanes, which it keeps: {} samples against {}", wave.samples.len(), wanted.len());
    assert_eq!(swelled.project.tracks[1], before.project.tracks[1], "wanted the other track left as it was");
}

#[test]
fn the_swell_is_rendered_without_the_master_the_sends_or_its_groups_processing_and_stays_in_its_group() {
    let mut sends = [0.0; SEND_COUNT];
    sends[0] = SEND_LEVEL;
    let tracks = vec![held(LEAD), group("band"), member(Track { sends, ..riser(ROOMY) }), member(held(OTHER))];
    let mut song = song(STUDIO_120.bpm, tracks);
    song.master = Return { gain: MASTER_GAIN, rack: vec![utility(PROCESSING_DB)], ..Return::DEFAULT };
    song.sends[0] = Return { rack: vec![return_echo()], ..Return::DEFAULT };
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let before = saved(&mut app);
    let swelled = press_swell(&mut app, &song, 2, 0);
    let (_, wave) = swelled.swell(2, ticks(ROOMY.0));
    let lone = alone(&song, 2, 0);
    let span = span_of(&song.tracks[2].clips[0]);
    let wanted = bounce(&lone, &source(&waves), span, Tail::Cut).expect("wanted the clip rendered alone");
    let mut mastered = lone.clone();
    mastered.master = song.master.clone();
    let mut sent = lone.clone();
    sent.tracks[2].sends = sends;
    let mut grouped = lone.clone();
    grouped.tracks[1] = Track { solo: false, ..song.tracks[1].clone() };
    for (what, kept) in [("the master's gain and rack", mastered), ("the send", sent), ("the group's fader and rack", grouped)] {
        let heard = bounce(&kept, &source(&waves), span, Tail::Cut).expect("wanted the clip rendered");
        assert!(heard != wanted, "wanted {what} to change the clip's render, so the test can tell");
    }
    assert!(wave.samples == backwards_tail(&song, &source(&waves), 2, 0), "wanted the swell rendered without the master, the send or the group's fader and rack, since it still plays through them");
    let track = &swelled.project.tracks[2];
    assert!(track.inside && swelled.project.group_of(2) == Some(1), "wanted the swelled track still inside its group at tracks/2");
    assert_eq!(track.sends, sends, "wanted the track's send kept");
    assert_eq!(swelled.project.master, before.project.master, "wanted the master left as it was");
}

#[test]
fn the_swelled_track_is_selected_with_its_swell_clip_picked() {
    let song = song(STUDIO_120.bpm, vec![held(LEAD), audio_track(RISER, vec![reverb()], vec![clip_of(TONE, BEFORE, NEIGHBOUR), clip_of(TONE, RISE, PRESSED)])]);
    let mut app = open(&song, &[tone()]);
    press_swell(&mut app, &song, 1, 1);
    let reply = call(&mut app, "read", r#"{"path":"selectedTrack"}"#);
    assert_eq!(json::parse(&reply.text).and_then(|value| value.as_f64()), Some(1.0), "wanted the swelled track, tracks/1, selected, got {}", reply.text);
    assert_eq!(picked(&mut app), vec![path(1, 1)], "wanted the swell clip picked, after the clip before it");
}

#[test]
fn swell_is_one_undo_step_and_redoes() {
    let song = song(STUDIO_120.bpm, vec![held(LEAD), riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    let after = press_swell(&mut app, &song, 1, 0);
    let (_, wave) = after.swell(1, ticks(ROOMY.0));
    command(&mut app, 'z', false);
    let undone = saved(&mut app);
    assert_eq!(undone.project.tracks, before.project.tracks, "wanted one undo to bring back the clip, its track's rack and kind, leaving the song as it was");
    command(&mut app, 'z', true);
    let redone = saved(&mut app);
    assert_eq!(redone.project.tracks, after.project.tracks, "wanted one redo to swell it again as it was");
    assert!(redone.swell(1, ticks(ROOMY.0)).1.samples == wave.samples, "wanted the redone swell to play the same wave");
}

#[test]
fn a_saved_song_holds_the_swell_wave_and_reopens_sounding_the_same() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (clip, wave) = swelled.swell(0, ticks(ROOMY.0));
    assert_eq!(wave.path, None, "wanted the swell's wave held in the song, with no file behind it");
    let pooled = swelled.document.get("waves").and_then(Json::as_array).map(|waves| waves.iter().filter_map(Wave::from_json).any(|kept| clip.file.as_ref().is_some_and(|file| file.name == kept.name) && kept.samples == wave.samples));
    assert_eq!(pooled, Some(true), "wanted the swell's wave kept inside the saved song");
    let mut reopened = open_text(&swelled.document.write());
    let again = saved(&mut reopened);
    assert_eq!(again.project.tracks, swelled.project.tracks, "wanted the reopened song to hold the swelled track as saved");
    assert!(again.swell(0, ticks(ROOMY.0)).1.samples == wave.samples, "wanted the reopened song to play the same swell wave");
    let span = (0, ticks(ROOMY.1));
    let first = bounce(&swelled.project, &swelled.waves, span, Tail::Cut).expect("wanted the saved song exported");
    let second = bounce(&again.project, &again.waves, span, Tail::Cut).expect("wanted the reopened song exported");
    assert!(first == second, "wanted the reopened song to sound the same as the saved one, sample for sample");
}

#[test]
fn the_mcp_swell_tool_lands_what_the_button_lands() {
    let song = song(STUDIO_120.bpm, vec![held(LEAD), audio_track(RISER, vec![reverb()], vec![clip_of(TONE, BEFORE, NEIGHBOUR), clip_of(TONE, RISE, PRESSED)])]);
    let waves = [tone()];
    let mut pressed = open(&song, &waves);
    let by_button = press_swell(&mut pressed, &song, 1, 1);
    let (_, button_wave) = by_button.swell(1, ticks(PRESSED.0));
    let mut picking = open(&song, &waves);
    pick(&mut picking, &song, 1, 1);
    let mut pathed = open(&song, &waves);
    for (what, app, args) in [("the picked clip", &mut picking, "{}"), ("a clip path with nothing picked", &mut pathed, r#"{"clip":"tracks/1/clips/1"}"#)] {
        let reply = asked(app, args);
        assert!(!reply.failed, "wanted swell taken for {what}, got {}", reply.text);
        assert_eq!(reply.text, "Swelling tracks/1/clips/1", "wanted the tool to name the clip it swells for {what}");
        swelled_away(app, &song, 1, 1);
        let by_tool = saved(app);
        assert_eq!(by_tool.project.tracks, by_button.project.tracks, "wanted the swell tool given {what} to land the same tracks and clips as the SWELL button");
        assert!(by_tool.swell(1, ticks(PRESSED.0)).1.samples == button_wave.samples, "wanted the swell tool given {what} to render the same wave as the SWELL button");
    }
}

#[test]
fn a_clip_that_rings_nothing_after_it_leaves_no_swell_and_says_silent() {
    let song = song(STUDIO_120.bpm, vec![audio_track(DRY, Vec::new(), vec![clip_of(SHORT, RISE, ROOMY)]), held(LEAD)]);
    let mut app = open(&song, &[short()]);
    let before = saved(&mut app);
    pick(&mut app, &song, 0, 0);
    press_word(&mut app, SWELL);
    let landed = swelled_away(&mut app, &song, 0, 0);
    assert!(landed.tracks[0].clips.is_empty() && landed.tracks[0].audio, "wanted the clip's body gone and no swell in its place, as nothing rang after it, got clips at {:?}", spans(&landed.tracks[0]));
    let fills = painted(&mut app);
    assert!(shown(&fills, SWELL, Tone::Ink50, READOUT_SCALE), "wanted a notice headed SWELL");
    assert!(shown(&fills, DRY, Tone::Ink75, READOUT_SCALE), "wanted the notice to name the track, {DRY}");
    assert!(shown(&fills, SILENT_NOTICE, Tone::Ink100, VALUE_SCALE), "wanted the notice to say {SILENT_NOTICE}");
    let after = saved(&mut app);
    let names: Vec<&str> = after.waves.iter().map(|wave| wave.name.as_str()).collect();
    assert!(!names.iter().any(|name| name.contains(SWELLED)), "wanted no swell wave kept for a swell that never rang, found {names:?}");
    assert_eq!(after.project.tracks[1], before.project.tracks[1], "wanted the other track left as it was");
}

#[test]
fn swell_is_offered_and_lands_in_a_song_holding_64_tracks() {
    let song = crowded(MOST_TRACKS);
    let mut app = open_looped(&song, &[tone()]);
    pick(&mut app, &song, 0, 0);
    assert!(header_word(&mut app, BOUNCE).is_none(), "wanted BOUNCE hidden with {MOST_TRACKS} tracks, as a bounce has nowhere to land");
    assert!(header_word(&mut app, SWELL).is_some(), "wanted SWELL offered with {MOST_TRACKS} tracks, as it swells the clip in place");
    press_word(&mut app, SWELL);
    swelled_away(&mut app, &song, 0, 0);
    let swelled = saved(&mut app);
    assert_eq!(swelled.project.tracks.len(), MOST_TRACKS, "wanted no track added or taken away");
    let (_, wave) = swelled.swell(0, ticks(ROOMY.0));
    assert!(wave.frames() > 0, "wanted the swell landed on the clip's own track");
}

#[test]
fn the_swell_wave_takes_a_fresh_name_leaving_a_wave_the_song_holds_untouched() {
    let taken = format!("{RISER} {SWELLED}");
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY), audio_track(OTHER, Vec::new(), vec![clip_of(&taken, BEFORE, EARLIER)])]);
    let mut app = open(&song, &[tone(), sine(&taken, SHORT_SECONDS)]);
    let before = saved(&mut app);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (_, wave) = swelled.swell(0, ticks(ROOMY.0));
    assert_eq!(wave.name, format!("{taken} 2"), "wanted the swell's wave given the next free name, as the song already holds a wave named {taken}");
    assert!(swelled.wave(&taken).samples == sine(&taken, SHORT_SECONDS).samples, "wanted the song's own {taken} kept as it was");
    assert_eq!(swelled.project.tracks[1], before.project.tracks[1], "wanted the other track still playing {taken}");
}

#[test]
fn a_tail_still_ringing_30_s_after_the_clip_stops_there() {
    let song = song(SLOW_BPM, vec![frozen_riser()]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let swelled = press_swell(&mut app, &song, 0, 0);
    let (clip, wave) = swelled.swell(0, ticks(FROZEN.0));
    let most = (SWELL_TAIL_SECONDS * EXPORT_RATE) as usize;
    let cycle = (EXPORT_RATE / TONE_HZ).ceil() as usize;
    assert!(wave.frames() <= most && wave.frames() + cycle > most, "wanted the frozen line still ringing when the render stops {SWELL_TAIL_SECONDS} s after the clip, so the swell is that long, got {} s", wave.seconds());
    assert!(wave.samples == backwards_tail(&song, &source(&waves), 0, 0), "wanted the swell to be the frozen line's {SWELL_TAIL_SECONDS} s after the clip, back to front");
    assert!(clip.start > 0 && clip.end() == ticks(FROZEN.0), "wanted the whole swell to fit before beat {}, got ticks {} to {}", FROZEN.0, clip.start, clip.end());
}
