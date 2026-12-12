use bp::app::{App, Event, Request};
use bp::browser::{Found, Item};
use bp::draw::{Fill, Rect, Tone};
use bp::face::{CELL, PITCH, READOUT_ROWS, W};
use bp::project::Project;
use std::f64::consts::TAU;
use support::{SAMPLE_RATE, browser_rect, centre, face_rect, painted, wav};

const ROOT: &str = "/x/Loops";
const LOOP: &str = "/x/Loops/loop.wav";
const SECONDS: f64 = 1.0;
const HZ: f64 = 110.0;
const LEVEL: f64 = 0.5;
const TOO_LONG_BYTES: u64 = 3_200_000;
const WAVE_ROW: i32 = 1;
const DEPTH: i32 = 1;
const AWAY: (i32, i32) = (1, 1);
const BROKEN: &[u8] = b"RIFF\x24\x00\x00\x00WAVEjunk, not a wave at all";

fn tone() -> Vec<i16> {
    (0..(SECONDS * SAMPLE_RATE) as usize).map(|i| ((TAU * HZ * i as f64 / SAMPLE_RATE).sin() * LEVEL * f64::from(i16::MAX)) as i16).collect()
}

fn browsing(bytes: u64) -> App {
    let session = format!("{{\"project\":{},\"aside\":\"browser\",\"keyboard\":false,\"folders\":[\"{ROOT}\"],\"unfolded\":[\"{ROOT}\"]}}", Project::new().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.listed(ROOT, vec![Found { path: String::from(LOOP), name: String::from("loop.wav"), item: Item::Wave(bytes) }]);
    app.take_requests();
    app
}

fn wave_row(fills: &[Fill]) -> Rect {
    let browser = browser_rect(fills);
    Rect::new(browser.x + (DEPTH + 1) * PITCH, browser.y + WAVE_ROW * PITCH, browser.w - (DEPTH + 1) * PITCH, CELL)
}

fn reads_on_hover(app: &mut App) -> Vec<Request> {
    let (x, y) = centre(wave_row(&painted(app)));
    app.event(Event::Move { x, y });
    painted(app);
    app.take_requests().into_iter().filter(|request| matches!(request, Request::Read { .. })).collect()
}

fn waveform_columns(fills: &[Fill]) -> Vec<Rect> {
    let face = face_rect(fills);
    let readout = Rect::new(face.x, face.y, W, READOUT_ROWS * PITCH);
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == 1 && fill.rect.h >= 2 && readout.contains(fill.rect.x, fill.rect.y)).map(|fill| fill.rect).collect()
}

#[test]
fn hovering_a_short_wave_draws_it_in_the_readout() {
    let bytes = wav(&tone());
    let mut app = browsing(bytes.len() as u64);
    assert_eq!(reads_on_hover(&mut app), [Request::Read { path: String::from(LOOP) }], "wanted the hovered wave read for its picture");
    assert!(waveform_columns(&painted(&mut app)).is_empty(), "wanted no waveform before the bytes arrive");
    app.read(String::from(LOOP), Some(bytes));
    let fills = painted(&mut app);
    let columns = waveform_columns(&fills);
    let face = face_rect(&fills);
    assert!(columns.len() > W as usize / 2, "wanted a waveform of columns across the readout, got {} columns", columns.len());
    assert!(columns.iter().any(|rect| rect.x > face.x + W * 3 / 4), "wanted the waveform to reach the right quarter of the readout, where a word never does");
    let middle = columns.iter().map(|rect| rect.y + rect.h / 2).min().unwrap_or(0);
    assert!(columns.iter().all(|rect| (rect.y + rect.h / 2 - middle).abs() <= 1), "wanted every column centred on one line");
}

#[test]
fn a_long_wave_keeps_the_word_and_is_not_read() {
    let mut app = browsing(TOO_LONG_BYTES);
    assert_eq!(reads_on_hover(&mut app), Vec::new(), "wanted a wave over the size cap left unread on hover");
    assert!(waveform_columns(&painted(&mut app)).is_empty(), "wanted the WAV word, not a waveform, for a long file");
}

#[test]
fn a_wave_that_will_not_parse_is_read_once_and_keeps_its_word() {
    let mut app = browsing(BROKEN.len() as u64);
    assert_eq!(reads_on_hover(&mut app), [Request::Read { path: String::from(LOOP) }], "wanted the hovered wave read for its picture");
    app.read(String::from(LOOP), Some(BROKEN.to_vec()));
    assert!(waveform_columns(&painted(&mut app)).is_empty(), "wanted the WAV word kept for a file that would not parse");
    app.event(Event::Move { x: AWAY.0, y: AWAY.1 });
    painted(&mut app);
    app.take_requests();
    assert_eq!(reads_on_hover(&mut app), Vec::new(), "wanted a wave that failed to parse remembered and not asked of the shell again on the next hover");
}
