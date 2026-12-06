use bp::app::{App, Event, Opened, Request};
use bp::arp::{Arp, Articulation, Transport};
use bp::audio::vision::Seer;
use bp::audio::{Audio, Tail};
use bp::core::Params as CoreParams;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{LABEL_SCALE, READOUT_SCALE};
use bp::font;
use bp::fx::params::{Delay, DelayMode, Reverb};
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Clip, Fade, Fades, Note, Project, Return, Row, SEND_COUNT, TICKS_PER_BEAT, Track, VELOCITY, beats};
use bp::wav::{self, Wav, Wave};
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{BLOCK, bounce, call, centre, core_layer, midi};

const SONG: &str = "/swell/songs/print.json";
const WIDE: i32 = 1900;
const TALL: i32 = 1400;
const RAIL: i32 = 45;
const TILES_RIGHT: i32 = 156;
const TEXT_SCALE: i32 = 2;
const AWAY: (i32, i32) = (1000, 5);
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(120);
const PRINT: &str = "PRINT";
const PRINT_DESC: &str = "Turns the track's tail after its last clip back to front, ending right where its first clip starts";
const SWELL: &str = "SWELL";
const SWELLED: &str = "Swell 1";
const RISER: &str = "Riser";
const PLAIN: &str = "Plain";
const EMPTY: &str = "Empty";
const EARLY: &str = "Early";
const TONE: &str = "tone";
const ECHOED: &str = "echoed";
const EXPORT_RATE: f64 = 48_000.0;
const SECONDS_PER_MINUTE: f64 = 60.0;
const CD_128: Pace = Pace { bpm: 128.0, rate: 44_100.0 };
const STUDIO_174: Pace = Pace { bpm: 174.0, rate: 48_000.0 };
const HIGH_137: Pace = Pace { bpm: 137.3, rate: 96_000.0 };
const STUDIO_120: Pace = Pace { bpm: 120.0, rate: 48_000.0 };
const SOURCE_SECONDS: f64 = 4.0;
const TONE_HZ: f64 = 220.0;
const TONE_LEVEL: f64 = 0.25;
const FULL_SCALE: f64 = 32_768.0;
const ROOMY: (i32, i32) = (16, 18);
const CRAMPED: (i32, i32) = (1, 3);
const AT_ZERO: (i32, i32) = (0, 2);
const TWO_CLIPS: [(i32, i32); 2] = [(8, 10), (12, 14)];
const ECHO_SPAN: (i32, i32) = (8, 12);
const ECHO_MS: f64 = 300.0;
const TONE_UNTIL: f64 = 1.5;
const CLICK_AT: f64 = 1.9;
const CLICK_FRAMES: usize = 48;
const CLICK_LEVEL: f64 = 0.5;
const CLICK_SLACK_SECONDS: f64 = 0.002;
const CLICK_ROOM_SECONDS: f64 = 0.05;
const LOOP: (i32, i32) = (4 * TICKS_PER_BEAT, 8 * TICKS_PER_BEAT);
const HELD_BEATS: i32 = 24;
const CORE_LEVEL: f64 = 0.5;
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

fn tone() -> Wave {
    let frames = (SOURCE_SECONDS * EXPORT_RATE) as usize;
    let pcm = (0..frames).map(|frame| quantum(TONE_LEVEL * (TAU * TONE_HZ * frame as f64 / EXPORT_RATE).sin())).collect();
    Wave::sound(String::from(TONE), EXPORT_RATE, 1, pcm)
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
    Wave::sound(String::from(ECHOED), EXPORT_RATE, 1, pcm)
}

fn reverb() -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Reverb(Reverb { dry: 0.0, ..Reverb::DEFAULT }), ..Slot::new(Kind::Reverb) })
}

fn echo() -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Delay(Delay { mode: DelayMode::Clean, time_l_ms: ECHO_MS, time_r_ms: ECHO_MS, feedback: 0.0, dry: 0.0, ..Delay::DEFAULT }), ..Slot::new(Kind::Delay) })
}

fn clip_of(name: &str, (from, until): (i32, i32)) -> Clip {
    Clip::audio(ticks(from), ticks(until - from), String::from(name), String::from(name))
}

fn swelling(name: &str, rack: Vec<Row>, clips: Vec<Clip>) -> Track {
    Track { name: String::from(name), rack, clips, swell: true, ..Track::audio() }
}

fn riser(span: (i32, i32)) -> Track {
    swelling(RISER, vec![reverb()], vec![clip_of(TONE, span)])
}

fn held(name: &str) -> Track {
    let mut patch = CoreParams::DEFAULT;
    patch.amp.sustain = 1.0;
    let note = Note { pitch: 60, start: 0.0, length: HELD_BEATS as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let clip = Clip { start: 0, length: ticks(HELD_BEATS), label: String::new(), notes: vec![note], file: None };
    Track { name: String::from(name), rack: vec![midi(Arp::DEFAULT), Row::Core(core_layer(CORE_LEVEL, patch))], clips: vec![clip], ..Track::blank() }
}

fn song(bpm: f64, tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.bpm = bpm;
    for track in tracks {
        let at = project.tracks.len();
        assert!(project.add_track_outside(at, track), "wanted room for every track of the song");
    }
    project
}

fn document(project: &Project, waves: &[Wave], range: Option<(i32, i32)>) -> String {
    let mut document = project.to_json();
    if let Json::Object(fields) = &mut document {
        fields.push((String::from("waves"), Json::Array(waves.iter().map(Wave::to_json).collect())));
        if let Some((start, end)) = range {
            fields.push((String::from("loopStartBeat"), Json::Number(beats(start))));
            fields.push((String::from("loopEndBeat"), Json::Number(beats(end))));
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

fn unsaid<'a>(fills: &[Fill], desc: &'a str) -> Vec<&'a str> {
    desc.split(' ').filter(|word| !shown(fills, word, Tone::Ink75, LABEL_SCALE)).collect()
}

fn print_cells(app: &mut App) -> Vec<Rect> {
    written(&painted(app), PRINT, Tone::Ink100, TEXT_SCALE).into_iter().filter(|rect| rect.y > RAIL && rect.x < TILES_RIGHT).collect()
}

fn print_cell(app: &mut App) -> Rect {
    let cells = print_cells(app);
    let [cell] = cells[..] else {
        panic!("wanted one PRINT cell on the tiles, found {cells:?}");
    };
    cell
}

fn park(app: &mut App) {
    app.event(Event::Move { x: AWAY.0, y: AWAY.1 });
}

fn press(app: &mut App, rect: Rect) {
    let (x, y) = centre(rect);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    park(app);
}

fn hovered(app: &mut App, rect: Rect) -> Vec<Fill> {
    let (x, y) = centre(rect);
    app.event(Event::Move { x, y });
    painted(app)
}

fn command(app: &mut App, letter: char, shift: bool) {
    app.event(Event::Key { key: Key::Char(letter), shift, command: true, repeat: false });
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
        assert!(started.elapsed() < PATIENCE, "wanted the render landed within {PATIENCE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn printed_at(app: &mut App, track: usize) -> Project {
    landed(app, |project| project.tracks.get(track).is_some_and(|owner| !owner.swell))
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

    fn print(&self, track: usize) -> (Clip, Arc<Wave>) {
        let owner = &self.project.tracks[track];
        let [clip] = owner.clips.as_slice() else {
            panic!("wanted one printed clip on tracks/{track}, found {}", owner.clips.len());
        };
        let name = clip.file.as_ref().map(|file| file.name.clone()).expect("wanted the printed clip to play a wave");
        (clip.clone(), self.wave(&name))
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

fn press_print(app: &mut App, track: usize) -> Saved {
    let cell = print_cell(app);
    press(app, cell);
    printed_at(app, track);
    saved(app)
}

fn span_of(track: &Track) -> (i32, i32) {
    let start = track.clips.iter().map(|clip| clip.start).min().expect("wanted a clip on the swell");
    let end = track.clips.iter().map(Clip::end).max().expect("wanted a clip on the swell");
    (start, end)
}

fn alone(project: &Project, track: usize) -> Project {
    let mut alone = project.clone();
    alone.master = Return::DEFAULT;
    for (index, other) in alone.tracks.iter_mut().enumerate() {
        other.solo = index == track;
        other.sends = [0.0; SEND_COUNT];
    }
    alone
}

fn rang(project: &Project, waves: &[Arc<Wave>], track: usize) -> Wave {
    let bytes = bounce(&alone(project, track), waves, span_of(&project.tracks[track]), Tail::Rings).expect("wanted the swell track rendered alone, ringing out");
    Wave::parse(String::from("rang"), String::new(), &bytes).expect("wanted the render to read as a wave")
}

fn sounding_frames(wave: &Wave) -> usize {
    let floor = wav::quantized(SILENCE).unsigned_abs();
    wave.pcm.iter().rposition(|sample| sample.unsigned_abs() > floor).map_or(0, |at| at / wave.channels + 1)
}

fn cut_frame(project: &Project, (start, end): (i32, i32)) -> usize {
    Transport { beat: beats(start), frame: 0, frames_per_beat: EXPORT_RATE * SECONDS_PER_MINUTE / project.bpm }.frame_of(beats(end)) as usize
}

fn backwards_tail(project: &Project, waves: &[Arc<Wave>], track: usize) -> Vec<i16> {
    let rang = rang(project, waves, track);
    let channels = rang.channels;
    let sounding = sounding_frames(&rang);
    let cut = cut_frame(project, span_of(&project.tracks[track])).min(sounding);
    rang.pcm[cut * channels..sounding * channels].chunks(channels).rev().flatten().copied().collect()
}

fn source(waves: &[Wave]) -> Vec<Arc<Wave>> {
    waves.iter().map(|wave| Arc::new(Wave::sound(wave.name.clone(), wave.rate, wave.channels, wave.pcm.clone()))).collect()
}

fn heard(project: &Project, waves: &[Arc<Wave>], rate: f64, frames: usize) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = Audio::open(rate, MAX_FRAMES, Seer::Inline);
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

fn lands_on_the_first_clips_start(pace: Pace) {
    let song = song(pace.bpm, vec![riser(ROOMY)]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let printed = press_print(&mut app, 0);
    let (clip, wave) = printed.print(0);
    let start = ticks(ROOMY.0);
    assert_eq!(clip.end(), start, "wanted the printed clip at {} to end on its first clip's start, beat {}", pace.named(), ROOMY.0);
    let seconds = wave_seconds(&clip, pace.bpm);
    assert!((seconds - wave.seconds()).abs() < ROUNDED, "wanted the printed wave's last sample on the clip's end at {}: the clip reaches {seconds} s into a wave {} s long", pace.named(), wave.seconds());
    assert!(wave.pcm == backwards_tail(&song, &source(&waves), 0), "wanted the print at {} to be exactly the ring after beat {} turned back to front, cut on the frame the grid rule gives", pace.named(), ROOMY.1);
    let on = pace.frame(start);
    let heard = heard(&printed.project, &printed.waves, pace.rate, on + (PAST_START_SECONDS * pace.rate) as usize);
    let last = last_sounding(&heard);
    assert_eq!(last, Some(on - 1), "wanted the printed swell at {} heard up to the frame before beat {}'s, frame {}, and silent from frame {on}; its last sound was at frame {last:?}", pace.named(), ROOMY.0, on - 1);
}

#[test]
fn the_printed_swell_lands_its_last_sample_on_the_first_clips_start_at_128_bpm_and_44_1_khz() {
    lands_on_the_first_clips_start(CD_128);
}

#[test]
fn the_printed_swell_lands_its_last_sample_on_the_first_clips_start_at_174_bpm_and_48_khz() {
    lands_on_the_first_clips_start(STUDIO_174);
}

#[test]
fn the_printed_swell_lands_its_last_sample_on_the_first_clips_start_at_137_3_bpm_and_96_khz() {
    lands_on_the_first_clips_start(HIGH_137);
}

#[test]
fn swelling_then_printing_turns_the_reverbs_ring_after_the_loop_back_to_front() {
    let song = song(STUDIO_120.bpm, vec![held("lead")]);
    let mut app = open_text(&document(&song, &[], Some(LOOP)));
    let cell = written(&painted(&mut app), SWELL, Tone::Ink100, TEXT_SCALE).into_iter().find(|rect| rect.y < RAIL).expect("wanted SWELL in the header with a loop set");
    press(&mut app, cell);
    landed(&mut app, |project| project.tracks.len() > song.tracks.len());
    let waiting = saved(&mut app);
    let at = song.tracks.len();
    assert!(waiting.project.tracks[at].swell, "wanted {SWELLED} waiting to be printed");
    let wanted = backwards_tail(&waiting.project, &waiting.waves, at);
    let printed = press_print(&mut app, at);
    let (clip, wave) = printed.print(at);
    assert_eq!(clip.end(), LOOP.0, "wanted the print to end where the loop, and the swell's clip, started");
    assert!(!wanted.is_empty() && wave.pcm == wanted, "wanted the print to be exactly the reverb's ring after the loop's end, back to front: {} samples against {}", wave.pcm.len(), wanted.len());
}

#[test]
fn printing_turns_the_reverbs_ring_after_the_last_clip_back_to_front_with_the_track_alone() {
    let song = song(STUDIO_120.bpm, vec![held("lead"), riser(ROOMY)]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let printed = press_print(&mut app, 1);
    let (_, wave) = printed.print(1);
    let wanted = backwards_tail(&song, &source(&waves), 1);
    let span = span_of(&song.tracks[1]);
    let mixed = bounce(&song, &source(&waves), span, Tail::Rings).expect("wanted the whole song rendered over the swell's clip");
    let lone = bounce(&alone(&song, 1), &source(&waves), span, Tail::Rings).expect("wanted the swell rendered alone over its clip");
    assert!(mixed != lone, "wanted the lead heard under the swell's clip and its ring, so the test can tell");
    assert!(wanted.len() as f64 / 2.0 / EXPORT_RATE > LONGEST_RING_SECONDS, "wanted the reverb to ring past {LONGEST_RING_SECONDS} s after the clip, so the test can tell, got {} frames", wanted.len() / 2);
    assert!(wave.pcm == wanted, "wanted the print to be exactly what the reverb rings after the clip, rendered with the track alone, back to front: {} samples against {}", wave.pcm.len(), wanted.len());
}

#[test]
fn a_swell_of_two_clips_prints_the_ring_after_the_last_ending_where_the_first_starts() {
    let clips = TWO_CLIPS.iter().map(|&span| clip_of(TONE, span)).collect();
    let song = song(STUDIO_120.bpm, vec![swelling(RISER, vec![reverb()], clips)]);
    let waves = [tone()];
    let mut app = open(&song, &waves);
    let printed = press_print(&mut app, 0);
    let (clip, wave) = printed.print(0);
    assert_eq!(clip.end(), ticks(TWO_CLIPS[0].0), "wanted the print to end where the first clip started");
    assert!(wave.pcm == backwards_tail(&song, &source(&waves), 0), "wanted the print to be the ring after beat {}, the last clip's end, back to front", TWO_CLIPS[1].1);
}

fn echo_song() -> Project {
    song(STUDIO_120.bpm, vec![swelling(RISER, vec![echo()], vec![clip_of(ECHOED, ECHO_SPAN)])])
}

#[test]
fn a_delays_echo_heard_after_the_last_clip_lands_as_long_before_the_first() {
    let (song, waves) = (echo_song(), [echoed()]);
    let mut app = open(&song, &waves);
    let printed = press_print(&mut app, 0);
    let (_, wave) = printed.print(0);
    assert!(wave.pcm == backwards_tail(&song, &source(&waves), 0), "wanted the print to be exactly the delay's output after the clip, back to front");
    let (start, end) = (ticks(ECHO_SPAN.0), ticks(ECHO_SPAN.1));
    let clip_seconds = |at: i32| beats(at) * SECONDS_PER_MINUTE / STUDIO_120.bpm;
    let after_end = clip_seconds(ticks(ECHO_SPAN.0)) + CLICK_AT + ECHO_MS / 1000.0 - clip_seconds(end);
    let wanted = ((clip_seconds(start) - after_end) * EXPORT_RATE).round() as usize;
    let heard = heard(&printed.project, &printed.waves, EXPORT_RATE, STUDIO_120.frame(start));
    let loudest = (0..heard[0].len()).max_by(|&a, &b| loudness(&heard, a).total_cmp(&loudness(&heard, b))).unwrap_or(0);
    let slack = (CLICK_SLACK_SECONDS * EXPORT_RATE) as usize;
    assert!(loudest.abs_diff(wanted) <= slack, "wanted the click's echo, heard {after_end} s after the clip's end, to sound {after_end} s before its start, at frame {wanted} within {slack}, heard it loudest at frame {loudest}");
}

#[test]
fn none_of_the_sound_during_the_clips_survives_the_print() {
    let (song, waves) = (echo_song(), [echoed()]);
    let mut app = open(&song, &waves);
    let printed = press_print(&mut app, 0);
    let (_, wave) = printed.print(0);
    let rang = rang(&song, &source(&waves), 0);
    let cut = cut_frame(&song, (ticks(ECHO_SPAN.0), ticks(ECHO_SPAN.1)));
    let during = rang.pcm[..cut * rang.channels].iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
    assert!(f64::from(during) / FULL_SCALE > TONE_LEVEL / 2.0, "wanted the tone's echo loud during the clip, so the test can tell, got a peak of {during}");
    assert_eq!(wave.frames(), sounding_frames(&rang) - cut, "wanted the print to hold only the frames rung from the clip's end, frame {cut} of the render, to its last sound");
    assert!(wave.pcm == backwards_tail(&song, &source(&waves), 0), "wanted the print to be exactly the delay's output after the clip, back to front");
    let peak = (0..wave.frames()).max_by_key(|&frame| (0..wave.channels).map(|channel| wave.pcm[frame * wave.channels + channel].unsigned_abs()).max()).unwrap_or(0);
    let room = (CLICK_ROOM_SECONDS * EXPORT_RATE) as usize;
    let floor = wav::quantized(SILENCE).unsigned_abs();
    let stray = (0..wave.frames()).filter(|frame| frame.abs_diff(peak) > room).find(|&frame| (0..wave.channels).any(|channel| wave.pcm[frame * wave.channels + channel].unsigned_abs() > floor));
    assert!(stray.is_none(), "wanted nothing in the print but the click's echo, within {CLICK_ROOM_SECONDS} s of frame {peak}; the tone heard during the clip sounded at print frame {stray:?}");
}

#[test]
fn a_print_with_room_before_it_keeps_its_whole_wave_with_no_fade_and_no_grid_snap() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let printed = press_print(&mut app, 0);
    let (clip, wave) = printed.print(0);
    let file = clip.file.clone().expect("wanted the printed clip to play a wave");
    let tick = tick_seconds(STUDIO_120.bpm);
    let reach = (wave.seconds() / tick).ceil() as i32;
    assert!(clip.start > 0 && clip.end() == ticks(ROOMY.0), "wanted the print after beat 0, ending on beat {}, got ticks {} to {}", ROOMY.0, clip.start, clip.end());
    assert!(file.head <= 0.0 && file.head > -tick, "wanted the clip to start within one tick before the wave's first sample, so all of it plays, not snapped to a grid line; head {} s against a tick of {tick} s", file.head);
    assert_eq!(clip.start, ticks(ROOMY.0) - reach, "wanted the clip {reach} ticks long, just enough for the {} s wave", wave.seconds());
    assert_eq!(file.fades, Fades::NONE, "wanted no fade on a print with room before it");
}

#[test]
fn a_swell_reaching_before_beat_0_is_cut_to_start_there_with_a_5_ms_fade_in() {
    let song = song(STUDIO_120.bpm, vec![riser(CRAMPED)]);
    let mut app = open(&song, &[tone()]);
    let printed = press_print(&mut app, 0);
    let (clip, wave) = printed.print(0);
    let file = clip.file.clone().expect("wanted the printed clip to play a wave");
    let start_seconds = beats(ticks(CRAMPED.0)) * SECONDS_PER_MINUTE / STUDIO_120.bpm;
    assert!(wave.seconds() > start_seconds, "wanted the reverb's ring longer than the {start_seconds} s before the clip, so the test can tell, got {} s", wave.seconds());
    assert_eq!((clip.start, clip.end()), (0, ticks(CRAMPED.0)), "wanted the print cut to start at beat 0 and end on beat {}", CRAMPED.0);
    assert!((file.head - (wave.seconds() - start_seconds)).abs() < ROUNDED, "wanted the clip to play the wave's last {start_seconds} s, head {} s into {} s", file.head, wave.seconds());
    let straight = matches!(file.fades, Fades { rise: Some(Fade { from, to, bend }), fall: None } if (from - file.head).abs() < ROUNDED && (to - from - FADE_SECONDS).abs() < ROUNDED && bend == 0.0);
    assert!(straight, "wanted a straight 5 ms fade-in from where the clip cuts in, {} s, and no fade-out, got {:?}", file.head, file.fades);
    let mut unfaded = printed.project.clone();
    if let Some(file) = &mut unfaded.tracks[0].clips[0].file {
        file.fades = Fades::NONE;
    }
    let checked = (FADE_CHECKED_SECONDS * EXPORT_RATE) as usize;
    let faded = heard(&printed.project, &printed.waves, EXPORT_RATE, checked);
    let plain = heard(&unfaded, &printed.waves, EXPORT_RATE, checked);
    let ramp = (FADE_SECONDS * EXPORT_RATE) as usize;
    assert!(loudness(&faded, 0) <= SILENT, "wanted the print silent on its first frame, under the fade, got {}", loudness(&faded, 0));
    for channel in 0..2 {
        let off = (0..ramp).filter(|&frame| plain[channel][frame].abs() > RATIO_FLOOR).map(|frame| (frame, f64::from(faded[channel][frame] / plain[channel][frame]), frame as f64 / ramp as f64)).find(|&(_, got, wanted)| (got - wanted).abs() > 1.0 / ramp as f64 + RATIO_SLACK);
        assert!(off.is_none(), "wanted the print to rise in a straight line over its first {ramp} frames, as (frame, gain, wanted) {off:?}");
        let after = (ramp + 1..checked).find(|&frame| faded[channel][frame].to_bits() != plain[channel][frame].to_bits());
        assert!(after.is_none(), "wanted the print untouched after its 5 ms fade, frame {after:?} differs");
    }
}

#[test]
fn live_playback_of_a_print_matches_its_export_sample_for_sample() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let printed = press_print(&mut app, 0);
    let span = (0, ticks(ROOMY.0 + EXPORT_PAST_BEATS));
    let bytes = bounce(&printed.project, &printed.waves, span, Tail::Cut).expect("wanted the printed song exported");
    let file = bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
    let live = heard(&printed.project, &printed.waves, EXPORT_RATE, file.len());
    let mut written = Wav::new(file.len());
    written.append(&live[0], &live[1]);
    let written = written.finish();
    let parted: Vec<(usize, [u8; BYTES_PER_FRAME], [u8; BYTES_PER_FRAME])> = written[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.iter().zip(file).enumerate().filter(|(_, (live, exported))| live != exported).map(|(frame, (live, exported))| (frame, *live, *exported)).collect();
    let sounding = live.iter().flatten().any(|sample| sample.abs() > SILENCE);
    assert!(sounding, "wanted the print heard in the render");
    assert!(parted.is_empty(), "wanted live playback of the print to match its export, sample for sample; {} of {} frames apart, the first as (frame, live bytes, exported bytes) {:?}", parted.len(), file.len(), &parted[..parted.len().min(SHOWN)]);
}

#[test]
fn print_keeps_the_name_and_drops_the_rack_and_the_swell_mark() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let printed = press_print(&mut app, 0);
    let track = &printed.project.tracks[0];
    assert!(track.name == RISER && track.audio, "wanted the printed track still an audio track named {RISER}, got {} {}", track.kind(), track.name);
    assert!(!track.swell, "wanted the swell mark gone");
    assert!(track.rack.is_empty(), "wanted the rack gone, its sound now in the print, got {:?}", track.rack);
    let labels: Vec<&str> = track.clips.iter().map(|clip| clip.label.as_str()).collect();
    assert_eq!(labels, vec![RISER], "wanted one clip, named for the track");
}

#[test]
fn print_is_one_undo_step_and_redoes() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    let after = press_print(&mut app, 0);
    let (_, wave) = after.print(0);
    command(&mut app, 'z', false);
    let undone = saved(&mut app);
    assert_eq!(undone.project.tracks, before.project.tracks, "wanted one undo to bring back the waiting swell, its rack, mark and clip");
    assert_eq!(print_cells(&mut app).len(), 1, "wanted PRINT offered again once the print is undone");
    command(&mut app, 'z', true);
    let redone = saved(&mut app);
    assert_eq!(redone.project.tracks, after.project.tracks, "wanted one redo to print it again as it was");
    assert!(redone.print(0).1.pcm == wave.pcm, "wanted the redone print to play the same wave");
}

#[test]
fn a_saved_song_holds_the_printed_wave_and_reopens_sounding_the_same() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let printed = press_print(&mut app, 0);
    let (clip, wave) = printed.print(0);
    let marked = printed.document.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.first()).map(|track| track.get("swell").is_some());
    assert_eq!(marked, Some(false), "wanted the printed track saved without a swell key");
    let pooled = printed.document.get("waves").and_then(Json::as_array).map(|waves| waves.iter().filter_map(Wave::from_json).any(|kept| clip.file.as_ref().is_some_and(|file| file.name == kept.name) && kept.pcm == wave.pcm));
    assert_eq!(pooled, Some(true), "wanted the printed wave kept inside the saved song");
    let mut reopened = open_text(&printed.document.write());
    let again = saved(&mut reopened);
    assert_eq!(again.project.tracks, printed.project.tracks, "wanted the reopened song to hold the printed track as saved");
    assert!(again.print(0).1.pcm == wave.pcm, "wanted the reopened song to play the same printed wave");
    assert_eq!(print_cells(&mut reopened).len(), 0, "wanted no PRINT on the reopened, printed track");
}

#[test]
fn the_mcp_print_tool_lands_what_the_button_lands() {
    let song = song(STUDIO_120.bpm, vec![held("lead"), riser(ROOMY)]);
    let waves = [tone()];
    let mut pressed = open(&song, &waves);
    let by_button = press_print(&mut pressed, 1);
    let mut asked = open(&song, &waves);
    let reply = call(&mut asked, "print", r#"{"track":1}"#);
    assert!(!reply.failed, "wanted print taken on a waiting swell, got {}", reply.text);
    printed_at(&mut asked, 1);
    let by_tool = saved(&mut asked);
    assert_eq!(by_tool.project.tracks, by_button.project.tracks, "wanted the print tool to land the same track and clip as the PRINT button");
    assert!(by_tool.print(1).1.pcm == by_button.print(1).1.pcm, "wanted the print tool to render the same wave as the PRINT button");
}

#[test]
fn the_mcp_print_tool_refuses_a_track_that_is_missing_not_a_swell_or_without_a_clip() {
    let plain = Track { name: String::from(PLAIN), clips: vec![clip_of(TONE, ROOMY)], ..Track::audio() };
    let empty = swelling(EMPTY, vec![reverb()], Vec::new());
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY), plain, empty]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    for (args, what) in [(r#"{"track":1}"#, "a plain audio track"), (r#"{"track":2}"#, "a swell holding no clip"), (r#"{"track":3}"#, "a track past the last"), ("{}", "no track named")] {
        let reply = call(&mut app, "print", args);
        assert!(reply.failed, "wanted print refused for {what}, got {}", reply.text);
    }
    let after = saved(&mut app);
    assert_eq!(after.project.tracks, before.project.tracks, "wanted refused prints to leave every track as it was");
}

#[test]
fn print_shows_only_on_a_swell_track_holding_a_clip() {
    let plain = Track { name: String::from(PLAIN), clips: vec![clip_of(TONE, ROOMY)], ..Track::audio() };
    let empty = swelling(EMPTY, vec![reverb()], Vec::new());
    let song = song(STUDIO_120.bpm, vec![plain, riser(ROOMY), empty]);
    let mut app = open(&song, &[tone()]);
    let cell = print_cell(&mut app);
    let fills = hovered(&mut app, cell);
    assert!(shown(&fills, RISER, Tone::Ink75, READOUT_SCALE), "wanted the one PRINT cell on {RISER}, the swell holding a clip");
    park(&mut app);
    press_print(&mut app, 1);
    assert!(print_cells(&mut app).is_empty(), "wanted PRINT gone once the swell is printed");
}

#[test]
fn print_is_not_offered_on_a_swell_whose_first_clip_starts_at_beat_0() {
    let song = song(STUDIO_120.bpm, vec![swelling(EARLY, vec![reverb()], vec![clip_of(TONE, AT_ZERO), clip_of(TONE, ROOMY)])]);
    let mut app = open(&song, &[tone()]);
    let before = saved(&mut app);
    assert!(print_cells(&mut app).is_empty(), "wanted no PRINT on a swell whose first clip starts at beat 0, leaving no room before it");
    let reply = call(&mut app, "print", r#"{"track":0}"#);
    assert!(reply.failed, "wanted print refused on a swell whose first clip starts at beat 0, got {}", reply.text);
    let after = saved(&mut app);
    assert_eq!(after.project.tracks, before.project.tracks, "wanted the swell left waiting as it was");
}

#[test]
fn hovering_print_names_the_track_and_says_what_it_does() {
    let song = song(STUDIO_120.bpm, vec![riser(ROOMY)]);
    let mut app = open(&song, &[tone()]);
    let cell = print_cell(&mut app);
    let fills = hovered(&mut app, cell);
    assert!(shown(&fills, PRINT, Tone::Ink50, READOUT_SCALE), "wanted the readout headed PRINT");
    assert!(shown(&fills, RISER, Tone::Ink75, READOUT_SCALE), "wanted the readout to name the track, {RISER}");
    let missing = unsaid(&fills, PRINT_DESC);
    assert!(missing.is_empty(), "wanted the readout to say: {PRINT_DESC}; words missing {missing:?}");
}
