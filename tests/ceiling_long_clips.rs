use bp::app::{App, Event};
use bp::audio::vision::Seer;
use bp::audio::{Audio, Renderer};
use bp::draw::{Fill, Rect, Tone};
use bp::face::FRAME;
use bp::keyboard::Key;
use bp::project::{Ceiling, Clip, DEFAULT_BPM, File, Project, TICKS_PER_BEAT, Track};
use bp::wav::Wave;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use support::{BLOCK, RATE, SAMPLE_RATE, painted, remembered, resumed_reading, wave_body};

const NAME: &str = "vocal";
const PATH: &str = "/long/vocal.wav";
const SECONDS: usize = 600;
const PERIOD: i32 = 480;
const LOUDNESS: [i32; 5] = [6_000, 30_000, 12_000, 26_000, 20_000];
const RIGHT_SHARE: (i32, i32) = (-3, 4);
const INSET: i32 = 4;
const GRIP: i32 = 12;
const COLUMN: i32 = 40;
const ORIGIN_REACH: f64 = 0.2;
const HIGH: f64 = 0.7;
const LOW: f64 = 0.45;
const MOVES: i32 = 24;
const REACH_SLACK: i32 = 2;
const INSTANT: Duration = Duration::from_millis(40);
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(120);
const AGREED_SECONDS: usize = 6;
const HELD_SECONDS: usize = 6;
const OPENED: Ceiling = Ceiling { from: 1.0, to: 590.0, level: -3.0 };

#[derive(Clone, Copy)]
struct View {
    body: Rect,
    middle: i32,
    half: i32,
}

struct Live {
    app: App,
    renderer: Renderer,
    frame: usize,
}

struct Reference {
    _audio: Audio,
    renderer: Renderer,
}

fn sound() -> Vec<i16> {
    let frames = SECONDS * RATE as usize;
    let mut pcm = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let loudness = LOUDNESS[(frame / RATE as usize) % LOUDNESS.len()];
        let left = ((frame as i32 % PERIOD) * 2 - PERIOD) * loudness / PERIOD;
        pcm.push(left as i16);
        pcm.push((left * RIGHT_SHARE.0 / RIGHT_SHARE.1) as i16);
    }
    pcm
}

fn vocal() -> Arc<Wave> {
    static VOCAL: OnceLock<Arc<Wave>> = OnceLock::new();
    Arc::clone(VOCAL.get_or_init(|| Arc::new(Wave::sound(String::from(NAME), SAMPLE_RATE, 2, sound()))))
}

fn stereo_wav(pcm: &[i16]) -> Vec<u8> {
    let data = pcm.len() * 2;
    let mut bytes = Vec::with_capacity(44 + data);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data as u32).to_le_bytes());
    for sample in pcm {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn file_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| stereo_wav(&vocal().pcm))
}

fn song(ceilings: &[Ceiling]) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = Track::audio();
    let beats = (SECONDS as f64 / 60.0 * DEFAULT_BPM) as i32;
    let file = File { ceilings: ceilings.to_vec(), ..File::new(String::from(NAME)) };
    project.tracks[0].clips = vec![Clip { file: Some(file), ..Clip::audio(0, beats * TICKS_PER_BEAT, String::from(NAME), String::from(NAME)) }];
    project
}

fn open() -> Live {
    open_with(&[])
}

fn open_with(ceilings: &[Ceiling]) -> Live {
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"automation\":false,\"beat_w\":120,\"aside\":\"wave\",\"picked\":[[0,0]],\"origins\":[{{\"name\":\"{NAME}\",\"from\":\"{PATH}\"}}]}}", song(ceilings).to_json().write());
    let mut app = resumed_reading(&session, file_bytes());
    let renderer = app.audio_started(SAMPLE_RATE, BLOCK, BLOCK as u32);
    painted(&mut app);
    Live { app, renderer, frame: 0 }
}

fn view(app: &mut App) -> View {
    let body = wave_body(&painted(app));
    View { body, middle: body.y + body.h / 2, half: body.h / 2 }
}

fn above(view: View, reach: f64) -> i32 {
    view.middle - 1 - (reach * f64::from(view.half)).round() as i32
}

fn painted_top(fills: &[Fill], view: View, x: i32) -> Option<i32> {
    let strokes: Vec<i32> = fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.x == x && fill.rect.w == 1 && fill.rect.h == FRAME).map(|fill| fill.rect.y).collect();
    strokes.iter().map(|&y| y + FRAME - 1).find(|&top| strokes.contains(&(2 * view.middle - 1 - top)))
}

fn modifiers(app: &mut App, shift: bool) {
    app.event(Event::Modifiers { shift, command: false });
}

fn timed(app: &mut App, x: i32, y: i32) -> (Duration, Vec<Fill>) {
    let started = Instant::now();
    app.event(Event::Move { x, y });
    let fills = painted(app);
    (started.elapsed(), fills)
}

fn sweep(app: &mut App, view: View, from: (i32, i32), reaches: impl Fn(i32) -> f64, xs: impl Fn(i32) -> i32) -> Vec<String> {
    let column = view.body.x + COLUMN;
    let mut problems = Vec::new();
    app.event(Event::Move { x: from.0, y: from.1 });
    app.event(Event::Down { x: from.0, y: from.1, clicks: 1 });
    for step in 1..=MOVES {
        let (x, y) = (xs(step), above(view, reaches(step)));
        let (took, fills) = timed(app, x, y);
        if took > INSTANT {
            problems.push(format!("move {step} to ({x}, {y}) took {took:?} to handle and paint"));
        }
        match painted_top(&fills, view, column) {
            Some(top) if (top - y).abs() <= REACH_SLACK => {}
            got => problems.push(format!("after move {step} to ({x}, {y}) the box's top edge was painted at {got:?} in column {column}")),
        }
    }
    let (x, y) = (xs(MOVES), above(view, reaches(MOVES)));
    let started = Instant::now();
    app.event(Event::Up { x, y });
    let fills = painted(app);
    let took = started.elapsed();
    if took > INSTANT {
        problems.push(format!("the release took {took:?} to handle and paint"));
    }
    if painted_top(&fills, view, column).is_none_or(|top| (top - y).abs() > REACH_SLACK) {
        problems.push(format!("after the release the box's top edge was painted at {:?}, not near {y}", painted_top(&fills, view, column)));
    }
    problems
}

fn draw_box(live: &mut Live, view: View) -> Vec<String> {
    let (left, right) = (view.body.x + INSET, view.body.x + view.body.w - INSET);
    modifiers(&mut live.app, true);
    let problems = sweep(&mut live.app, view, (left, above(view, ORIGIN_REACH)), |step| if step % 2 == 0 { HIGH } else { LOW }, |step| left + COLUMN + (right - left - COLUMN) * step / MOVES);
    modifiers(&mut live.app, false);
    problems
}

fn drag_top(live: &mut Live, view: View, to: f64) -> Vec<String> {
    let column = view.body.x + COLUMN;
    let top = painted_top(&painted(&mut live.app), view, column).expect("wanted the box's top edge painted before grabbing it");
    sweep(&mut live.app, view, (column + GRIP, top), |step| HIGH + (to - HIGH) * f64::from(step) / f64::from(MOVES), |_| column + GRIP)
}

fn reference(project: &Project) -> Reference {
    let (mut audio, renderer) = Audio::open(SAMPLE_RATE, BLOCK, Seer::Inline);
    audio.sync(project, None, &[], &[vocal()]);
    audio.play(0.0);
    Reference { _audio: audio, renderer }
}

fn block(renderer: &mut Renderer) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    renderer.render(&mut l, &mut r);
    [l, r]
}

fn caught_up(project: &Project, frames: usize) -> Reference {
    let mut reference = reference(project);
    for _ in 0..frames / BLOCK {
        block(&mut reference.renderer);
    }
    reference
}

fn play(live: &mut Live) {
    live.app.event(Event::Key { key: Key::Space, shift: false, command: false, repeat: false });
}

fn boxed(project: &Project) -> Ceiling {
    let ceilings = project.tracks[0].clips[0].file.as_ref().map(|file| file.ceilings.clone()).unwrap_or_default();
    let [ceiling] = ceilings[..] else {
        panic!("wanted one box on the clip, found {ceilings:?}");
    };
    ceiling
}

fn landed(live: &mut Live, reference: &mut Reference, from: usize) -> Result<usize, String> {
    let started = Instant::now();
    let wanted = AGREED_SECONDS * RATE as usize / BLOCK;
    let mut agreed = 0;
    while agreed < wanted {
        if started.elapsed() > PATIENCE || live.frame + BLOCK > SECONDS * RATE as usize {
            return Err(format!("the live sound never matched the rendered one for {AGREED_SECONDS} s running inside the box, {:?} and {} s of playback after the release", started.elapsed(), live.frame / RATE as usize));
        }
        live.app.tick(TICK);
        let (heard, wanted_block) = (block(&mut live.renderer), block(&mut reference.renderer));
        live.frame += BLOCK;
        agreed = if live.frame > from && heard == wanted_block { agreed + 1 } else { 0 };
    }
    Ok(live.frame)
}

#[test]
fn every_move_drawing_a_box_across_a_ten_minute_clip_paints_the_box_at_once() {
    let mut live = open();
    let view = view(&mut live.app);
    let problems = draw_box(&mut live, view);
    assert!(problems.is_empty(), "wanted each move of a SHIFT-drag across a ten-minute stereo clip handled and painted within {INSTANT:?}, the box's top edge under the pointer; {}", problems.join("; "));
}

#[test]
fn a_box_drawn_on_a_ten_minute_clip_plays_live_exactly_as_rendered_once_its_curve_is_ready() {
    let mut live = open();
    let view = view(&mut live.app);
    let problems = draw_box(&mut live, view);
    assert!(problems.is_empty(), "wanted the box drawn at once; {}", problems.join("; "));
    let project = remembered(&mut live.app);
    let from = (boxed(&project).from * SAMPLE_RATE).ceil() as usize;
    let mut reference = reference(&project);
    play(&mut live);
    if let Err(problem) = landed(&mut live, &mut reference, from) {
        panic!("wanted the live app, ticking as it runs, to play the boxed clip sample for sample as a render does once the curve is worked out; {problem}");
    }
}

#[test]
fn dragging_a_box_on_a_ten_minute_clip_keeps_the_last_curve_playing_until_the_new_one_is_ready() {
    let mut live = open();
    let view = view(&mut live.app);
    let problems = draw_box(&mut live, view);
    assert!(problems.is_empty(), "wanted the box drawn at once; {}", problems.join("; "));
    let first = remembered(&mut live.app);
    let from = (boxed(&first).from * SAMPLE_RATE).ceil() as usize;
    let mut before = reference(&first);
    play(&mut live);
    if let Err(problem) = landed(&mut live, &mut before, from) {
        panic!("wanted the first box heard as rendered once ready; {problem}");
    }
    let problems = drag_top(&mut live, view, LOW);
    assert!(problems.is_empty(), "wanted each move dragging the box's top edge painted at once; {}", problems.join("; "));
    let lowered = remembered(&mut live.app);
    assert!(boxed(&lowered).level < boxed(&first).level, "wanted the drag to lower the ceiling from {} dB, got {} dB", boxed(&first).level, boxed(&lowered).level);
    for _ in 0..HELD_SECONDS * RATE as usize / BLOCK {
        let (heard, wanted) = (block(&mut live.renderer), block(&mut before.renderer));
        live.frame += BLOCK;
        assert!(heard == wanted, "wanted the box's last curve kept playing, never a missing or half-made one, until the app next picks up the new curve; at {:.3} s the live sound left it", live.frame as f64 / SAMPLE_RATE);
    }
    let (mut after, now) = (caught_up(&lowered, live.frame), live.frame);
    if let Err(problem) = landed(&mut live, &mut after, now) {
        panic!("wanted the lowered box heard as rendered once its curve is ready; {problem}");
    }
}

#[test]
fn a_ten_minute_clip_opened_with_a_box_plays_it_exactly_from_the_first_sample() {
    let mut live = open_with(&[OPENED]);
    let mut reference = reference(&song(&[OPENED]));
    play(&mut live);
    for _ in 0..AGREED_SECONDS * RATE as usize / BLOCK {
        let (heard, wanted) = (block(&mut live.renderer), block(&mut reference.renderer));
        live.frame += BLOCK;
        assert!(heard == wanted, "wanted a song opened with a box on its ten-minute clip to play the box exactly as rendered from the first sample, the curve worked out before playing; at {:.3} s the live sound left it", live.frame as f64 / SAMPLE_RATE);
    }
}
