use bp::app::{App, Event, Extent, Request};
use bp::arp::{Arp, Articulation};
use bp::core::Params;
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use std::time::{Duration, Instant};
use support::{HEIGHT, WIDTH, beat_frame, core_layer, midi};

const BEAT: i32 = TICKS_PER_BEAT;
const FILE_CELL_CENTRE: (i32, i32) = (60, 26);
const EXPORT_AUDIO_ITEM_CENTRE: (i32, i32) = (60, 357);
const EXPORT_LOOP_ITEM_CENTRE: (i32, i32) = (60, 389);
const LOOPED: &str = ",\"loopStartBeat\":0,\"loopEndBeat\":4";
const SAVED: &str = ",\"path\":\"/x/Songs/Tune.json\"";
const HEADER: usize = 68;
const HOLD: usize = 2 * 48_000;
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(60);
const PATH: &str = "/x/whole.wav";

fn song(end: Option<i32>) -> Project {
    let mut patch = Params::DEFAULT;
    patch.amp.sustain = 1.0;
    patch.amp.release_ms = 40.0;
    let note = Note { pitch: 60, start: 0.0, length: 8.0, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(0.8, patch))];
    project.tracks[0].clips = vec![Clip { start: 0, length: 8 * BEAT, label: String::new(), notes: vec![note], file: None }];
    project.firm_end = end.map(|beat| beat * BEAT);
    project
}

fn open(project: &Project, extra: &str) -> App {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"keyboard\":false,\"palette\":false{extra}}}", project.to_json().write())), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    app.draw(WIDTH, HEIGHT);
}

fn asked(app: &mut App, item: (i32, i32)) -> Vec<(String, String, Extent)> {
    click(app, FILE_CELL_CENTRE);
    click(app, item);
    app.take_requests().into_iter().filter_map(|request| match request {
        Request::Export { name, message, extent } => Some((name, message, extent)),
        _ => None,
    }).collect()
}

fn delivered(app: &mut App) -> usize {
    let started = Instant::now();
    loop {
        app.tick(TICK);
        for request in app.take_requests() {
            if let Request::Exported { bytes, .. } = request {
                return (bytes.len() - HEADER) / 6;
            }
        }
        assert!(started.elapsed() < PATIENCE, "wanted the export handed over within {PATIENCE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn export_audio_is_offered_without_a_loop_and_asks_for_the_whole_song() {
    let mut app = open(&song(None), "");
    let asked = asked(&mut app, EXPORT_AUDIO_ITEM_CENTRE);
    assert_eq!(asked, [(String::from("Baking Powder Export.wav"), String::from("Export Audio · 2 Bars"), Extent::Song)], "wanted Export Audio, with no loop set, to ask where the whole two-bar song goes under the unsaved song's name");
}

#[test]
fn a_saved_songs_exports_offer_its_name_and_its_name_with_loop() {
    let mut app = open(&song(None), &format!("{SAVED}{LOOPED}"));
    let whole = asked(&mut app, EXPORT_AUDIO_ITEM_CENTRE);
    assert_eq!(whole.first().map(|(name, ..)| name.as_str()), Some("Tune.wav"), "wanted Export Audio to offer the song's own name, got {whole:?}");
    let looped = asked(&mut app, EXPORT_LOOP_ITEM_CENTRE);
    assert_eq!(looped.first().map(|(name, ..)| name.as_str()), Some("Tune Loop.wav"), "wanted Export Loop to offer the song's name followed by Loop, got {looped:?}");
}

#[test]
fn export_audio_counts_the_song_to_its_firm_end() {
    let mut app = open(&song(Some(40)), LOOPED);
    let asked = asked(&mut app, EXPORT_AUDIO_ITEM_CENTRE);
    assert_eq!(asked.first().map(|(_, message, extent)| (message.as_str(), *extent)), Some(("Export Audio · 10 Bars", Extent::Song)), "wanted Export Audio to span the song from beat 0 to its firm end on beat 40, the loop set aside, got {asked:?}");
}

#[test]
fn a_firm_end_on_an_empty_song_offers_no_export_of_silence() {
    let mut empty = Project::new();
    empty.firm_end = Some(16 * BEAT);
    let mut app = open(&empty, "");
    let asked = asked(&mut app, EXPORT_AUDIO_ITEM_CENTRE);
    assert!(asked.is_empty(), "wanted no export asked for from a song with a firm end and no clips, got {asked:?}");
}

#[test]
fn export_audio_with_a_loop_set_renders_the_whole_song_ringing_out() {
    let mut app = open(&song(None), LOOPED);
    app.export_to(String::from(PATH), Extent::Song);
    let got = delivered(&mut app);
    let song = beat_frame(8);
    assert!(got >= song + HOLD, "wanted the whole eight-beat song and two seconds of its tail, at least {} frames, not the four-beat loop, got {got}", song + HOLD);
}
