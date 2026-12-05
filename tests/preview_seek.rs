use bp::app::{App, Event, Request};
use bp::arp::Arp;
use bp::audio::vision::Seer;
use bp::audio::{Audio, Cue, Renderer};
use bp::browser::{Found, Item};
use bp::draw::{Fill, Rect, Tone};
use bp::face::{CELL, H, PITCH, READOUT_ROWS, W, pictured_rect};
use bp::project::warp::{ENVELOPE_MAX, Loop, Warped, decay_frames};
use bp::project::{Clip, Project};
use bp::wav::Wave;
use std::sync::Arc;
use support::{BLOCK, CHORD, FRAMES_PER_BEAT, LEVEL, SAMPLE_RATE, browser_rect, channels_apart, core, face_rect, midi, painted, peak_of, wav};

const MAX_FRAMES: usize = 512;
const FADE: usize = 64;
const FULL: f32 = 32_768.0;
const RAMP_FRAMES: usize = 24_000;
const LOUDEST: f32 = 0.6;
const LOOP_FRAMES: usize = 96_000;
const SWEEP_FRAMES: usize = 48_000;
const ROOT: &str = "/x/Samples";
const SWEEP: &str = "/x/Samples/sweep.wav";
const NEAR: f32 = 1e-3;
const STRETCH: usize = 20;

fn ramp() -> Vec<i16> {
    (0..RAMP_FRAMES).map(|frame| frame as i16).collect()
}

fn sweep() -> Vec<i16> {
    (0..SWEEP_FRAMES).map(|frame| (frame * usize::from(i16::MAX as u16) / SWEEP_FRAMES) as i16).collect()
}

fn wave(samples: &[i16]) -> Arc<Wave> {
    Arc::new(Wave::parse(String::from("take.wav"), String::from("/x/take.wav"), &wav(samples)).expect("wanted the test file to read"))
}

fn looped(samples: &[i16]) -> Box<Cue> {
    Box::new(Cue { wave: wave(samples), warp: None, once: false })
}

fn in_time(audio: &mut Audio) -> Box<Cue> {
    let wave = wave(&vec![1_000; LOOP_FRAMES]);
    let warp = Warped { beats: audio.beats_of(&wave), ratio: 1.0, mode: Loop::Rest, tau: decay_frames(ENVELOPE_MAX, wave.rate) };
    Box::new(Cue { wave, warp: Some(warp), once: false })
}

fn song() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), core(LEVEL)];
    project.tracks[0].clips.push(Clip::chord(0, String::new(), &CHORD));
    project
}

fn blocks(renderer: &mut Renderer, count: usize) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut out = [Vec::with_capacity(count * BLOCK), Vec::with_capacity(count * BLOCK)];
    for _ in 0..count {
        renderer.render(&mut l, &mut r);
        out[0].extend_from_slice(&l);
        out[1].extend_from_slice(&r);
    }
    out
}

fn song_under(seeks: [Option<f64>; 2]) -> ([Vec<f32>; 2], Vec<f64>) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, Seer::Inline);
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(&song(), None, &[], &[]);
    audio.play(0.0);
    audio.preview(Some(looped(&vec![0; LOOP_FRAMES])));
    let mut out = blocks(&mut renderer, STRETCH);
    let mut places = Vec::new();
    for seek in seeks {
        if let Some(to) = seek {
            audio.preview_from(to);
        }
        let more = blocks(&mut renderer, STRETCH);
        places.push(place(&audio) / LOOP_FRAMES as f64);
        out[0].extend(&more[0]);
        out[1].extend(&more[1]);
    }
    (out, places)
}

fn place(audio: &Audio) -> f64 {
    audio.preview_progress().expect("wanted the preview's place told") * LOOP_FRAMES as f64
}

fn steepest(before: f32, out: &[f32]) -> f32 {
    std::iter::once(before).chain(out.iter().copied()).zip(out).map(|(from, to)| (to - from).abs()).fold(0.0, f32::max)
}

fn sought(renderer: &mut Renderer, audio: &Audio, to: f64, last: f32) -> Vec<f32> {
    audio.preview_from(to);
    let [out, _] = blocks(renderer, 1);
    let landed = (to * RAMP_FRAMES as f64) as usize;
    for (frame, sample) in out.iter().enumerate().skip(FADE) {
        assert_eq!(*sample, (landed + frame) as f32 / FULL, "wanted the preview playing on from {to} of the way through, frame {} of the file heard {frame} frames after the seek", landed + frame);
    }
    let step = steepest(last, &out);
    assert!(step <= LOUDEST / FADE as f32, "wanted the seek crossfaded over {FADE} frames, no frame moving the output more than a fade's own step, got a step of {step}");
    out
}

fn open() -> App {
    let session = format!("{{\"project\":{},\"aside\":\"browser\",\"keyboard\":false,\"folders\":[\"{ROOT}\"],\"unfolded\":[\"{ROOT}\"]}}", Project::new().to_json().write());
    let mut app = App::new();
    app.resume(&session);
    app.take_requests();
    app.listed(ROOT, vec![Found { path: String::from(SWEEP), name: String::from("sweep.wav"), item: Item::Wave(u64::MAX) }]);
    app.take_requests();
    app
}

fn serve(app: &mut App) {
    loop {
        let requests = app.take_requests();
        if requests.is_empty() {
            return;
        }
        for request in requests {
            if let Request::Read { path } = request {
                app.read(path, Some(wav(&sweep())));
            }
        }
    }
}

fn press(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
}

fn pictured(fills: &[Fill]) -> bool {
    let face = face_rect(fills);
    let readout = Rect::new(face.x, face.y, W, READOUT_ROWS * PITCH);
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == 1 && fill.rect.h >= 2 && readout.contains(fill.rect.x, fill.rect.y)).count() > W as usize / 2
}

fn shown_at(app: &mut App, (x, y): (i32, i32)) -> bool {
    app.event(Event::Move { x, y });
    pictured(&painted(app))
}

#[test]
fn a_seek_plays_the_preview_on_from_the_place_asked_forwards_or_back_through_a_crossfade() {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, MAX_FRAMES, Seer::Inline);
    audio.sync(&Project::new(), None, &[], &[]);
    audio.preview(Some(looped(&ramp())));
    let [played, _] = blocks(&mut renderer, 4);
    let last = played[played.len() - 1];
    assert_eq!(last, (played.len() - 1) as f32 / FULL, "wanted the ramp file heard frame for frame before any seek");
    let forward = sought(&mut renderer, &audio, 0.75, last);
    let back = sought(&mut renderer, &audio, 0.25, forward[BLOCK - 1]);
    assert!(back[BLOCK - 1] < forward[BLOCK - 1] && forward[BLOCK - 1] > 10.0 * last, "wanted the first seek far ahead of where the file was and the second back behind it");
}

#[test]
fn a_seek_in_the_preview_leaves_the_song_exactly_as_it_plays_without_one() {
    let ((alone, _), (sought, places)) = (song_under([None, None]), song_under([Some(0.7), Some(0.2)]));
    let played = (STRETCH * BLOCK) as f64 / LOOP_FRAMES as f64;
    assert!((places[0] - 0.7 - played).abs() < 1e-9 && (places[1] - 0.2 - played).abs() < 1e-9, "wanted the silent preview moved to 0.7 then 0.2 of its length, got it at {places:?} {STRETCH} blocks after each seek");
    assert!(peak_of(&sought[0]) > 0.01, "wanted the song sounding under the preview");
    assert_eq!(channels_apart(&sought, &alone), [None, None], "wanted the song's own output untouched, bit for bit, by seeks in the preview playing over it");
}

#[test]
fn a_preview_in_time_with_the_song_jumps_by_whole_beats_while_it_plays_and_to_the_place_asked_when_parked() {
    let (mut parked, mut renderer) = Audio::open(SAMPLE_RATE, MAX_FRAMES, Seer::Inline);
    parked.sync(&song(), None, &[], &[]);
    let cue = in_time(&mut parked);
    parked.preview(Some(cue));
    blocks(&mut renderer, 4);
    parked.preview_from(0.7);
    blocks(&mut renderer, 1);
    let landed = place(&parked) - BLOCK as f64;
    assert!((landed - 0.7 * LOOP_FRAMES as f64).abs() < 1e-6, "wanted a parked song to let the preview land exactly 0.7 of the way through, at frame {}, got frame {landed}", 0.7 * LOOP_FRAMES as f64);
    let (mut playing, mut renderer) = Audio::open(SAMPLE_RATE, MAX_FRAMES, Seer::Inline);
    playing.sync(&song(), None, &[], &[]);
    playing.play(0.0);
    blocks(&mut renderer, 1);
    let cue = in_time(&mut playing);
    playing.preview(Some(cue));
    blocks(&mut renderer, 100);
    let mut from = place(&playing);
    assert!(from > 0.0 && from < FRAMES_PER_BEAT, "wanted the preview counted in on the song's beat and under way, got it at frame {from}");
    for to in [0.7, 0.1, 0.45] {
        playing.preview_from(to);
        blocks(&mut renderer, 1);
        let landed = place(&playing) - BLOCK as f64;
        let jumped = (landed - from) / FRAMES_PER_BEAT;
        assert!((jumped - jumped.round()).abs() < 1e-6, "wanted the preview to jump a whole number of beats while the song plays, keeping its place in the beat, got {jumped} beats from frame {from} to {landed}");
        assert!((landed - to * LOOP_FRAMES as f64).abs() <= FRAMES_PER_BEAT / 2.0, "wanted the jump to land within half a beat of {to} of the way through, got frame {landed}");
        from = landed + BLOCK as f64;
    }
}

#[test]
fn the_readout_keeps_the_previewing_wave_on_its_panel_and_button_column_and_a_press_on_it_seeks() {
    let mut app = open();
    let mut renderer = app.audio_started(SAMPLE_RATE, MAX_FRAMES, BLOCK as u32);
    app.take_requests();
    let fills = painted(&mut app);
    let (browser, face, picture) = (browser_rect(&fills), face_rect(&fills), pictured_rect(READOUT_ROWS));
    let row = (browser.x + 2 * PITCH + (browser.w - 2 * PITCH) / 2, browser.y + PITCH + CELL / 2);
    let on_picture = |share: f64| (face.x + picture.x + (f64::from(picture.w) * share) as i32, face.y + picture.y + picture.h / 2);
    assert!(!shown_at(&mut app, on_picture(0.5)), "wanted no wave on the readout before anything previews");
    press(&mut app, row);
    serve(&mut app);
    let [started, _] = blocks(&mut renderer, 2);
    assert!(started[2 * BLOCK - 1] > 0.0 && started[2 * BLOCK - 1] < 0.02, "wanted the sweep previewing from its quiet start, got {}", started[2 * BLOCK - 1]);
    assert!(pictured(&painted(&mut app)), "wanted the previewing wave on the readout with the pointer on its row");
    assert!(shown_at(&mut app, on_picture(0.5)), "wanted the previewing wave kept on the readout with the pointer on the panel itself");
    let beside = (face.x + W + browser.x) / 2;
    for y in (face.y + CELL / 2..face.y + H).step_by(PITCH as usize) {
        assert!(shown_at(&mut app, (beside, y)), "wanted the previewing wave kept on the readout with the pointer in the button column beside it, at {beside},{y}");
    }
    let cell = (face.x + W / 2, face.y + H - PITCH / 2);
    assert!(!shown_at(&mut app, cell), "wanted the readout to follow the pointer onto a face cell, away from the previewing wave");
    assert!(shown_at(&mut app, row), "wanted the readout back on the wave with the pointer on its row");
    for share in [0.75, 0.25] {
        let at = on_picture(share);
        press(&mut app, at);
        let to = (f64::from(at.0 - face.x - picture.x) + 0.5) / f64::from(picture.w);
        let [out, _] = blocks(&mut renderer, 1);
        let wanted = ((to * SWEEP_FRAMES as f64) as usize + BLOCK - 1) as f32 / SWEEP_FRAMES as f32;
        assert!((out[BLOCK - 1] - wanted).abs() < NEAR, "wanted a press {share} of the way along the pictured wave to play on from there, the sweep near {wanted} a block later, got {}", out[BLOCK - 1]);
    }
}
