use bp::app::{App, Event, Extent, Request};
use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::draw::{Fill, Rect, Tone};
use bp::flatten;
use bp::fx::{Kind, Slot};
use bp::grid::PLAYHEAD_W;
use bp::keyboard::Key;
use bp::project::{Clip, Note, Project, Row, SongNote, TICKS_PER_BEAT, VELOCITY};
use bp::ruler;
use bp::wav::Wav;
use std::time::{Duration, Instant};
use support::{AUDIBLE, BLOCK, SILENT, HEIGHT, SAMPLE_RATE, WIDTH, beat_frame, channels_apart, core_layer, first_frame_apart, frames, inline, midi, painted, peak_of, song_render};

const BEAT: i32 = TICKS_PER_BEAT;
const FADE: usize = 960;
const END_BEATS: i32 = 4;
const AFTER: f64 = 2.0;
const DECAY_TRAVEL: f64 = 0.828;
const RELEASE_MS: f64 = 500.0;
const SHORT_RELEASE_MS: f64 = 40.0;
const HEADER: usize = 68;
const SCALE: f32 = 8_388_608.0;
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(60);
const PATH: &str = "/x/firm.wav";
const MAX_FRAMES: usize = 4_096;
const START_MARK: &str = ",\"playheadBeat\":1";

fn patch(release_ms: f64) -> Params {
    let mut patch = Params::DEFAULT;
    patch.amp.sustain = 1.0;
    patch.amp.release_ms = release_ms;
    patch
}

fn held(start: f32, length: f32) -> Clip {
    let note = Note { pitch: 60, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN };
    Clip { start: 0, length: (start + length).ceil() as i32 * BEAT, label: String::new(), notes: vec![note], file: None }
}

fn song(clip: Clip, release_ms: f64, ringing: bool, end: Option<i32>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].clips = vec![clip];
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(0.8, patch(release_ms)))];
    if ringing {
        let mut reverb = Slot { wet: 0.5, ..Slot::new(Kind::Reverb) };
        assert!(reverb.params.set_travel("SPACE", "DECAY", DECAY_TRAVEL), "wanted the reverb's decay set");
        project.tracks[0].rack.push(Row::Effect(reverb));
    }
    project.firm_end = end.map(|beat| beat * BEAT);
    project
}

fn sustained(end: Option<i32>) -> Project {
    song(held(0.0, END_BEATS as f32), SHORT_RELEASE_MS, false, end)
}

fn engine(project: &Project) -> (Audio, Renderer) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], &[]);
    audio.set_end(project.firm_end.map(|end| f64::from(end) / f64::from(BEAT)));
    (audio, renderer)
}

fn run(audio: &mut Audio, renderer: &mut Renderer, frames: usize, ticking: bool) -> [Vec<f32>; 2] {
    let (mut left, mut right) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    while left.len() < frames {
        let n = BLOCK.min(frames - left.len());
        renderer.render(&mut l[..n], &mut r[..n]);
        left.extend_from_slice(&l[..n]);
        right.extend_from_slice(&r[..n]);
        if ticking {
            audio.tick(n as f32 / SAMPLE_RATE as f32);
        }
    }
    [left, right]
}

fn played(project: &Project, frames: usize) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = engine(project);
    audio.play(0.0);
    run(&mut audio, &mut renderer, frames, false)
}

fn share(k: usize) -> f32 {
    (0.5 - 0.5 * (std::f64::consts::PI * k as f64 / FADE as f64).cos()) as f32
}

fn silent_from(samples: &[f32], from: usize) -> Option<usize> {
    samples[from..].iter().position(|sample| *sample != 0.0).map(|at| from + at)
}

fn quiet_from(samples: &[f32], from: usize) -> Option<usize> {
    samples[from..].iter().position(|sample| sample.abs() >= SILENT).map(|at| from + at)
}

#[test]
fn playback_fades_over_960_frames_of_raised_cosine_that_reach_zero_on_the_end_sample() {
    let end = beat_frame(END_BEATS as usize);
    let total = end + frames(AFTER);
    let open = song_render(&sustained(None), total);
    let got = played(&sustained(Some(END_BEATS)), total);
    for channel in 0..2 {
        assert_eq!(first_frame_apart(&got[channel][..end - FADE], &open[channel][..end - FADE]), None, "wanted channel {channel} untouched, sample for sample, until the fade's {FADE} frames before the end");
        let shaped: Vec<(usize, f32, f32)> = (1..FADE).map(|k| (k, got[channel][end - k], open[channel][end - k] * share(k))).filter(|(_, got, wanted)| got.to_bits() != wanted.to_bits()).take(8).collect();
        assert!(shaped.is_empty(), "wanted channel {channel}'s last {FADE} frames before the end shaped by a raised cosine falling to its last step on the frame before the end, got (frames before the end, got, wanted) {shaped:?}");
        assert_eq!(got[channel][end], 0.0, "wanted channel {channel} at zero on the end sample");
        assert_eq!(silent_from(&got[channel], end), None, "wanted channel {channel} silent from the end sample on, where the note's release would ring");
    }
    assert!(peak_of(&open[0][end..end + FADE]) > AUDIBLE, "wanted the song without a firm end still sounding past beat {END_BEATS}, so the silence is the end's doing");
}

#[test]
fn nothing_rings_past_the_end_and_the_next_play_starts_clean() {
    let project = song(held(2.0, 2.0), RELEASE_MS, true, Some(END_BEATS + 2));
    let end = beat_frame(END_BEATS as usize + 2);
    let (mut audio, mut renderer) = engine(&project);
    audio.play(0.0);
    let first = run(&mut audio, &mut renderer, end + frames(AFTER), true);
    assert!(peak_of(&first[0][end - FADE - BLOCK..end - FADE]) > AUDIBLE, "wanted the reverb and the release ringing as the end nears");
    for (channel, samples) in first.iter().enumerate() {
        assert_eq!(quiet_from(samples, end), None, "wanted channel {channel} under {SILENT}, the reverb's own floor on silence, from the end on while stopped, no reverb tail or release ringing");
    }
    assert!(audio.ended(), "wanted the engine to say the play ended at the firm end");
    audio.play(0.0);
    let again = run(&mut audio, &mut renderer, beat_frame(2), true);
    for (channel, samples) in again.iter().enumerate() {
        assert_eq!(quiet_from(samples, 0), None, "wanted channel {channel} of the next play under {SILENT} over its two empty beats, nothing from before the end coming back");
    }
}

#[test]
fn a_loop_inside_the_firm_end_still_loops() {
    let project = song(held(0.0, 8.0), SHORT_RELEASE_MS, false, Some(8));
    let (mut audio, mut renderer) = engine(&project);
    audio.set_loop(Some((0.0, 4.0)));
    audio.play(0.0);
    let out = run(&mut audio, &mut renderer, beat_frame(12), true);
    assert!(!audio.ended(), "wanted a loop from beat 0 to 4 inside a firm end on beat 8 never to reach the end");
    assert!(audio.position().beat < 4.0, "wanted the playhead inside the loop after twelve beats, got beat {}", audio.position().beat);
    assert!(peak_of(&out[0][beat_frame(9)..beat_frame(11)]) > AUDIBLE, "wanted the held note still sounding nine to eleven beats in, the loop going round");
}

#[test]
fn a_stop_before_the_firm_end_rings_its_tails_as_with_no_end() {
    let stopped = |end: Option<i32>| {
        let (mut audio, mut renderer) = engine(&song(held(0.0, 8.0), RELEASE_MS, true, end));
        audio.play(0.0);
        let mut before = run(&mut audio, &mut renderer, beat_frame(2), false);
        audio.stop();
        let after = run(&mut audio, &mut renderer, frames(1.0), false);
        for (channel, samples) in after.into_iter().enumerate() {
            before[channel].extend(samples);
        }
        before
    };
    let open = stopped(None);
    let firm = stopped(Some(8));
    assert_eq!(channels_apart(&firm, &open), [None, None], "wanted a stop on beat 2, well before a firm end on beat 8, to play and ring out sample for sample as with no firm end");
    let tail = peak_of(&firm[0][beat_frame(2) + frames(0.1)..beat_frame(2) + frames(0.2)]);
    assert!(tail > AUDIBLE, "wanted the release and reverb still ringing a tenth of a second after the stop, got a peak of {tail}");
}

fn resumed(project: &Project, extra: &str) -> App {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"keyboard\":false,\"palette\":false{extra}}}", project.to_json().write())), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn delivered(app: &mut App) -> Vec<u8> {
    let started = Instant::now();
    loop {
        app.tick(TICK);
        for request in app.take_requests() {
            if let Request::Exported { bytes, .. } = request {
                return bytes;
            }
        }
        assert!(started.elapsed() < PATIENCE, "wanted the export handed over within {PATIENCE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn left_of(wav: &[u8]) -> Vec<f32> {
    wav[HEADER..].as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / SCALE).step_by(2).collect()
}

#[test]
fn export_audio_with_a_firm_end_is_cut_hard_on_the_end_with_no_fade() {
    let end = beat_frame(END_BEATS as usize);
    let mut app = resumed(&sustained(Some(END_BEATS)), "");
    app.export_to(String::from(PATH), Extent::Song);
    let exported = left_of(&delivered(&mut app));
    assert_eq!(exported.len(), end, "wanted Export Audio to run exactly to the firm end, {end} frames, with no tail");
    let [l, r] = song_render(&sustained(None), end);
    let mut live = Wav::new(end);
    live.append(&l, &r);
    let live = left_of(&live.finish());
    let apart: Vec<(usize, f32, f32)> = (end - FADE..end).filter(|&at| exported[at].to_bits() != live[at].to_bits()).map(|at| (at, exported[at], live[at])).take(8).collect();
    assert!(apart.is_empty(), "wanted the export's last {FADE} frames as the song plays with no end, the held note cut unfaded, got (frame, exported, unfaded) {apart:?}");
    assert!(peak_of(&exported[end - BLOCK..]) > AUDIBLE, "wanted the held note loud right up to the cut");
}

#[test]
fn a_midi_rows_printed_clips_stop_at_the_firm_end() {
    let note = |start: f64, end: f64| SongNote { start, end, pitch: 60, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let notes = [note(0.0, 6.0), note(6.0, 10.0), note(9.0, 11.0)];
    let spans = |clips: Vec<Clip>| clips.iter().map(|clip| (clip.start / BEAT, clip.end() / BEAT)).collect::<Vec<_>>();
    assert_eq!(spans(flatten::print(&[], &notes, 8 * BEAT)), [(0, 8)], "wanted the print stopped at a firm end on beat 8, the note across it cut there and the note past it left out");
    assert_eq!(spans(flatten::print(&[], &notes, bp::project::LONGEST_TICKS)), [(0, 11)], "wanted the same notes printed whole with no firm end");
}

fn advance(app: &mut App, renderer: &mut Renderer, total: usize) {
    let (mut l, mut r) = (vec![0.0; MAX_FRAMES], vec![0.0; MAX_FRAMES]);
    let mut done = 0;
    while done < total {
        let n = (total - done).min(BLOCK);
        renderer.render(&mut l[..n], &mut r[..n]);
        done += n;
        app.tick(n as f32 / SAMPLE_RATE as f32);
    }
}

fn playhead(fills: &[Fill], stopped: &[Fill]) -> Vec<Rect> {
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == PLAYHEAD_W && fill.rect.h > ruler::H && !stopped.iter().any(|other| other.rect == fill.rect)).map(|fill| fill.rect).collect()
}

fn space(app: &mut App) {
    app.event(Event::Key { key: Key::Space, shift: false, command: false, repeat: false });
    app.tick(BLOCK as f32 / SAMPLE_RATE as f32);
}

#[test]
fn playback_stops_by_itself_at_the_firm_end_and_the_next_play_starts_from_the_start_mark() {
    let mut app = resumed(&sustained(Some(END_BEATS)), START_MARK);
    let mut renderer = app.audio_started(SAMPLE_RATE, MAX_FRAMES, BLOCK as u32);
    app.take_requests();
    let stopped = painted(&mut app);
    space(&mut app);
    let start = playhead(&painted(&mut app), &stopped);
    assert_eq!(start.len(), 1, "wanted one playhead line the moment play is pressed, got {start:?}");
    advance(&mut app, &mut renderer, beat_frame(END_BEATS as usize) + frames(0.5));
    let after = playhead(&painted(&mut app), &stopped);
    assert!(after.is_empty(), "wanted playback stopped by itself half a second past the firm end, no playhead line left, got {after:?}");
    space(&mut app);
    let again = playhead(&painted(&mut app), &stopped);
    assert_eq!(again, start, "wanted the next play to start from the start mark on beat 1, where the first began");
}
