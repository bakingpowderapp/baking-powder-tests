use bp::app::{App, Opened, Request};
use bp::json::{self, Json};
use bp::mcp::{self, Call, Pulse, Reply};
use bp::project::{Clip, DEFAULT_BPM, Project, TICKS_PER_BEAT, Track};
use bp::wav::{Depth, Wave};
use std::f64::consts::TAU;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;
use support::{HEIGHT, SAMPLE_RATE, WIDTH, call, pcm16};

const SONG: &str = "/preview/songs/song.json";
const NAME: &str = "strikes";
const BEATS: i32 = 4;
const FRAMES_PER_BEAT: usize = (SAMPLE_RATE * 60.0 / DEFAULT_BPM) as usize;
const STRIKES: [usize; 2] = [1, 3];
const SOUNDING: usize = 4_800;
const STRIKE_HZ: f64 = 1_000.0;
const STRIKE_PEAK: f64 = 16_384.0;
const PREVIEW_RATE: u32 = 22_050;
const PREVIEW_SECONDS: f64 = 30.0;
const PREVIEW_PER_BEAT: f64 = PREVIEW_RATE as f64 * 60.0 / DEFAULT_BPM;
const HEADER: usize = 44;
const NEAR_PEAK: f64 = 0.1;
const QUIET: i16 = 64;
const EDGE: usize = 256;
const LONG_FROM: f64 = 8.0;
const LONG_UNTIL: f64 = 88.0;
const PATIENCE: Duration = Duration::from_secs(120);
const TICK: f32 = 0.01;
const PAUSE: Duration = Duration::from_millis(2);
const PORTS: std::ops::Range<u16> = 47_300..47_400;
const DROP_THE_SECOND_STRIKE: &str = r#"{"edits":[{"path":"tracks/0","cut":2},{"path":"tracks/0/clips/1","value":null}]}"#;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

struct Preview {
    rate: u32,
    channels: u16,
    bits: u16,
    samples: Vec<i16>,
}

fn strikes() -> Vec<i16> {
    let mut pcm = vec![0i16; BEATS as usize * FRAMES_PER_BEAT];
    for beat in STRIKES {
        for at in 0..SOUNDING {
            pcm[beat * FRAMES_PER_BEAT + at] = (STRIKE_PEAK * (TAU * STRIKE_HZ * at as f64 / SAMPLE_RATE).sin()).round() as i16;
        }
    }
    pcm
}

fn song() -> String {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = Track::audio();
    project.tracks[0].clips.push(Clip::audio(0, BEATS * TICKS_PER_BEAT, String::from(NAME), String::from(NAME)));
    let mut document = project.to_json();
    if let Json::Object(fields) = &mut document {
        fields.push((String::from("waves"), Json::Array(vec![Wave::sound(String::from(NAME), SAMPLE_RATE, 1, Depth::Pcm16, pcm16(strikes())).to_json()])));
    }
    document.write()
}

fn folder(name: &str) -> String {
    let root = std::env::temp_dir().join(format!("bp-preview-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&root).expect("wanted a folder for the render to land in");
    root.to_string_lossy().into_owned()
}

fn struck(root: Option<&str>) -> App {
    let mut app = App::new();
    app.draw(WIDTH, HEIGHT);
    if let Some(root) = root {
        app.folder_picked(Some(String::from(root)));
    }
    let opened = app.opened(String::from(SONG), Some(&song()), None);
    assert_eq!(opened, Opened::Project, "wanted the song of two strikes to open, got {opened:?}");
    app.take_requests();
    app
}

fn tick(app: &mut App, files: &mut Vec<String>) {
    app.tick(TICK);
    for request in app.take_requests() {
        if let Request::Exported { path, .. } = request {
            app.exported(path.clone(), true);
            files.push(path);
        }
    }
    std::thread::sleep(PAUSE);
}

fn listened(app: &mut App, args: &str) -> (Reply, Vec<String>) {
    let (listen, waiting) = Call::new("listen", json::parse(args).unwrap_or_else(|| panic!("wanted {args} to parse")));
    app.deliver(listen);
    let answer = std::thread::spawn(move || waiting.reply(PATIENCE, &Pulse::default()));
    let mut files = Vec::new();
    while !answer.is_finished() {
        tick(app, &mut files);
    }
    let reply = answer.join().expect("wanted the listen answered");
    assert!(!reply.failed, "wanted listen {args} answered, got {}", reply.text);
    (reply, files)
}

fn heard(app: &mut App, args: &str) -> (Json, Option<Preview>) {
    let (reply, _) = listened(app, args);
    (report(&reply.text), reply.audio.as_deref().map(preview))
}

fn report(text: &str) -> Json {
    json::parse(text).unwrap_or_else(|| panic!("wanted listen to answer JSON, got {text}"))
}

fn unbase64(text: &str) -> Vec<u8> {
    let sextets: Vec<u32> = text.bytes().take_while(|&byte| byte != b'=').map(|byte| ALPHABET.iter().position(|&letter| letter == byte).unwrap_or_else(|| panic!("wanted base64, got byte {byte}")) as u32).collect();
    sextets.chunks(4).flat_map(|chunk| {
        let word = chunk.iter().enumerate().fold(0u32, |word, (index, sextet)| word | sextet << (18 - 6 * index));
        word.to_be_bytes()[1..chunk.len()].to_vec()
    }).collect()
}

fn preview(text: &str) -> Preview {
    let bytes = unbase64(text);
    assert!(bytes.len() >= HEADER, "wanted a WAV header, got {} bytes", bytes.len());
    let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let long = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    assert_eq!((&bytes[0..4], &bytes[8..16], &bytes[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]), "wanted a RIFF WAVE with its data chunk after the format");
    assert_eq!((long(4) as usize, long(16), word(20)), (bytes.len() - 8, 16, 1), "wanted a plain PCM format and a RIFF size matching the bytes");
    let (channels, rate, bits) = (word(22), long(24), word(34));
    assert_eq!((long(28), word(32)), (rate * u32::from(channels) * u32::from(bits) / 8, channels * bits / 8), "wanted the byte rate and block size to agree with the format");
    assert_eq!(long(40) as usize, bytes.len() - HEADER, "wanted the data chunk to hold the rest of the bytes");
    let samples = bytes[HEADER..].as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
    Preview { rate, channels, bits, samples }
}

fn peak(samples: &[i16]) -> i16 {
    samples.iter().map(|sample| sample.saturating_abs()).max().unwrap_or(0)
}

fn beat_at(beat: f64) -> usize {
    (beat * PREVIEW_PER_BEAT).round() as usize
}

fn struck_at(preview: &Preview, beat: usize) -> bool {
    let from = beat_at(beat as f64);
    let sounding = (SOUNDING as f64 * f64::from(PREVIEW_RATE) / SAMPLE_RATE) as usize;
    let loud = f64::from(peak(&preview.samples[from..from + sounding]));
    let quiet_after = peak(&preview.samples[from + sounding + EDGE..beat_at(beat as f64 + 1.0) - EDGE]);
    assert!(quiet_after < QUIET, "wanted silence after the strike at beat {beat}, got a peak of {quiet_after}");
    if loud < QUIET as f64 {
        return false;
    }
    assert!((loud / STRIKE_PEAK - 1.0).abs() < NEAR_PEAK, "wanted the strike at beat {beat} at its own level, the mono mean of two like channels, got a peak of {loud}");
    true
}

#[test]
fn preview_returns_the_render_as_mono_sixteen_bit_audio_at_22050_hz() {
    let mut app = struck(None);
    let (report, kept) = heard(&mut app, r#"{"preview":true}"#);
    let preview = kept.expect("wanted the reply to carry audio with preview");
    assert_eq!((preview.rate, preview.channels, preview.bits), (PREVIEW_RATE, 1, 16), "wanted mono 16-bit at 22050 Hz");
    let seconds = f64::from(BEATS) * 60.0 / DEFAULT_BPM;
    let wanted = seconds * f64::from(PREVIEW_RATE);
    assert!((preview.samples.len() as f64 - wanted).abs() <= 1.0, "wanted {wanted} frames for {seconds} s, got {}", preview.samples.len());
    assert!(peak(&preview.samples[..beat_at(1.0) - EDGE]) < QUIET, "wanted silence before the first strike");
    assert_eq!(STRIKES.map(|beat| struck_at(&preview, beat)), [true, true], "wanted both strikes heard where they sit");
    assert_eq!(report.get("previewUntilBeat"), None, "wanted no previewUntilBeat when the whole render fits");
    let (_, none) = heard(&mut app, r#"{"fromBeat":0,"untilBeat":2}"#);
    assert!(none.is_none(), "wanted no audio without preview");
}

#[test]
fn a_long_render_previews_its_first_thirty_seconds_and_says_where_it_stops() {
    let mut app = struck(None);
    let span = format!("\"fromBeat\":{LONG_FROM},\"untilBeat\":{LONG_UNTIL}");
    let (whole, none) = heard(&mut app, &format!("{{{span}}}"));
    assert!(none.is_none() && whole.get("previewUntilBeat").is_none(), "wanted neither audio nor previewUntilBeat without preview, got {}", whole.write());
    let (cut, kept) = heard(&mut app, &format!("{{{span},\"preview\":true}}"));
    let preview = kept.expect("wanted a render cached without preview rendered again to carry audio");
    let wanted = PREVIEW_SECONDS * f64::from(PREVIEW_RATE);
    assert!((preview.samples.len() as f64 - wanted).abs() <= 1.0, "wanted {wanted} frames, thirty seconds, got {}", preview.samples.len());
    let until = LONG_FROM + PREVIEW_SECONDS * DEFAULT_BPM / 60.0;
    assert_eq!(cut.get("previewUntilBeat").and_then(Json::as_f64), Some(until), "wanted previewUntilBeat at beat {until}, thirty seconds after fromBeat, got {}", cut.write());
    let (again, plain) = heard(&mut app, &format!("{{{span}}}"));
    assert!(plain.is_none() && again.get("previewUntilBeat").is_none(), "wanted the cached render answered without audio when preview is left out, got {}", again.write());
}

#[test]
fn preview_holds_the_render_alongside_against_path_and_difference() {
    let root = folder("kept");
    let mut app = struck(Some(&root));
    let (before, _) = heard(&mut app, "{}");
    let revision = before.get("revision").and_then(Json::as_f64).expect("wanted the listen to tell its revision");
    let cut = call(&mut app, "write", DROP_THE_SECOND_STRIKE);
    assert!(!cut.failed, "wanted the second strike cut away, got {}", cut.text);
    let mut heard_against = Vec::new();
    for (name, extra) in [("against", String::new()), ("difference", format!(",\"difference\":\"{root}/difference.wav\"")), ("path", format!(",\"path\":\"{root}/render.wav\""))] {
        let against = if name == "path" { String::new() } else { format!(",\"against\":{revision}") };
        let (reply, files) = listened(&mut app, &format!("{{\"fromBeat\":0,\"untilBeat\":{BEATS},\"preview\":true{against}{extra}}}"));
        let preview = preview(reply.audio.as_deref().unwrap_or_else(|| panic!("wanted audio with preview and {name}")));
        let wanted_files = usize::from(name != "against");
        assert_eq!(files.len(), wanted_files, "wanted {wanted_files} file kept with {name}, got {files:?}");
        heard_against.push((name, STRIKES.map(|beat| struck_at(&preview, beat))));
    }
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(heard_against, vec![("against", [true, false]), ("difference", [true, false]), ("path", [true, false])], "wanted every preview to hold this render, the first strike and not the cut one, never the difference");
}

#[test]
fn the_reply_carries_the_preview_as_an_audio_content_block() {
    let mut app = struck(None);
    let (server, calls) = PORTS.clone().find_map(|port| mcp::listen(port, false, Arc::default(), Arc::default())).expect("wanted a free port for the MCP server");
    let port = server.port();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"listen","arguments":{"preview":true}}}"#;
    let asked = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("wanted the MCP server to take a connection");
        write!(stream, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).expect("wanted the request sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("wanted the response read");
        answer
    });
    let mut files = Vec::new();
    while !asked.is_finished() {
        while let Ok(call) = calls.try_recv() {
            app.deliver(call);
        }
        tick(&mut app, &mut files);
    }
    let answer = asked.join().expect("wanted the response");
    drop(server);
    let (_, body) = answer.split_once("\r\n\r\n").unwrap_or_else(|| panic!("wanted an HTTP response, got {answer}"));
    let result = json::parse(body).and_then(|reply| reply.get("result").cloned()).unwrap_or_else(|| panic!("wanted a JSON-RPC result, got {body}"));
    assert_eq!(result.get("isError"), Some(&Json::Bool(false)), "wanted the listen answered, got {}", result.write());
    let content = result.get("content").and_then(Json::as_array).unwrap_or_else(|| panic!("wanted content, got {}", result.write()));
    let kinds: Vec<&str> = content.iter().filter_map(|block| block.get("type").and_then(Json::as_str)).collect();
    assert_eq!(kinds, vec!["text", "audio"], "wanted the report then the audio");
    let audio = &content[1];
    assert_eq!(audio.get("mimeType").and_then(Json::as_str), Some("audio/wav"), "wanted the audio named as WAV");
    let preview = preview(audio.get("data").and_then(Json::as_str).expect("wanted the audio's data as base64"));
    assert_eq!((preview.rate, preview.channels, preview.bits), (PREVIEW_RATE, 1, 16), "wanted mono 16-bit at 22050 Hz over the wire");
    assert_eq!(STRIKES.map(|beat| struck_at(&preview, beat)), [true, true], "wanted both strikes in the audio sent");
}
