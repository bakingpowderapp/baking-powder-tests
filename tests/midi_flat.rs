use bp::app::{App, Event};
use bp::arp::{Arp, Articulation, MidiRow, Style};
use bp::core::Params;
use bp::core::params::{Envelope, Osc};
use bp::division::Division;
use bp::face::{CELL, PITCH, READOUT_ROWS};
use bp::flatten;
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT};
use support::{AUDIBLE, FRAMES_PER_BEAT, call, channels_apart, core_layer, face_rect, frames, midi, painted, peak_of, remembered, sent_notes, song_render, struck, unseeded};

const FLAT: (i32, i32) = (5, 12);
const SECOND_MIDI: usize = 2;
const BEATS: f64 = 4.0;
const TAIL_SECONDS: f64 = 0.5;
const KEYS: [(u8, f32, f32, u8); 3] = [(60, 0.0, 4.0, 100), (64, 0.0, 4.0, 90), (67, 1.0, 3.0, 110)];
const LEVEL: f64 = 0.4;

fn above() -> Arp {
    Arp { on: true, style: Style::Up, rate: Division::Eighth, gate: 0.75, ..Arp::DEFAULT }
}

fn below() -> Arp {
    Arp { on: true, style: Style::Down, rate: Division::Sixteenth, gate: 0.5, steps: 2, ..Arp::DEFAULT }
}

fn layer(sine: f64, decay_ms: f64) -> Row {
    let mut patch = Params::DEFAULT;
    patch.osc1 = Osc { levels: [1.0 - sine, 0.0, 0.0, sine], ..Osc::with_level(0.8) };
    patch.amp = Envelope { attack_ms: 2.0, decay_ms, sustain: 0.4, release_ms: 20.0, ..Envelope::DEFAULT };
    Row::Core(core_layer(LEVEL, patch))
}

fn playing(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rack;
    let notes = KEYS.iter().map(|&(pitch, start, length, velocity)| Note { pitch, start, length, velocity, articulation: Articulation::PLAIN }).collect();
    project.tracks[0].clips.push(Clip { start: 0, length: BEATS as i32 * TICKS_PER_BEAT, label: String::new(), notes, file: None });
    project
}

fn end() -> usize {
    (BEATS * FRAMES_PER_BEAT).round() as usize + frames(TAIL_SECONDS)
}

fn open(project: &Project, open: usize) -> App {
    let session = format!("{{\"project\":{},\"open\":{open},\"keyboard\":false,\"palette\":false}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    painted(&mut app);
    app.take_requests();
    app
}

fn press_flat(app: &mut App) {
    let face = face_rect(&painted(app));
    let (x, y) = (face.x + FLAT.1 * PITCH + CELL / 2, face.y + (READOUT_ROWS + FLAT.0) * PITCH + CELL / 2);
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
}

fn sounds_as_before(flat: &Project, before: &Project, what: &str) {
    let (got, wanted) = (song_render(flat, end()), song_render(before, end()));
    let peak = peak_of(&got[0]).max(peak_of(&got[1]));
    assert!(peak > AUDIBLE, "wanted {what} heard after FLAT, got a peak of {peak}");
    assert_eq!(channels_apart(&got, &wanted), [None, None], "wanted {what} to sound bit for bit as the arp did before FLAT, got the left and right channels apart from these frames");
}

#[test]
fn flat_prints_the_rows_notes_into_the_clip_and_turns_its_arp_off() {
    let project = playing(vec![midi(below()), layer(0.0, 90.0)]);
    let printed = flatten::print(&project.tracks[0].clips, &sent_notes(&project, 0, 0), project.limit());
    let mut app = open(&project, 0);
    press_flat(&mut app);
    let flat = remembered(&mut app);
    assert_eq!(flat.tracks.len(), 1, "wanted FLAT on the track's only MIDI row to keep one track, got {}", flat.tracks.len());
    assert_eq!(flat.tracks[0].clips, printed, "wanted FLAT to print the MIDI row's notes into the clip");
    assert_eq!(unseeded(&flat.tracks[0].rack), vec![struck(Arp { on: false, ..below() }), layer(0.0, 90.0)], "wanted the row's arp off, its VEL at 127 now the notes carry it, and its Core kept");
    sounds_as_before(&flat, &project, "the printed clip");
}

#[test]
fn flat_on_a_chained_row_beside_another_core_is_refused_and_changes_nothing() {
    let rack = vec![midi(above()), layer(1.0, 200.0), Row::Midi(MidiRow { arp: below(), ..MidiRow::DEFAULT }), layer(0.0, 90.0)];
    let project = playing(rack);
    assert_eq!(flatten::refusal(&project, 0, SECOND_MIDI), Some("Track has more than one Core"), "wanted the chained row's FLATTEN asleep on a track holding two Cores, with the words it shows");
    let mut app = open(&project, SECOND_MIDI);
    let before = call(&mut app, "read", "{}").text;
    press_flat(&mut app);
    assert_eq!(call(&mut app, "read", "{}").text, before, "wanted FLATTEN on the chained row to leave the song as it was, nothing printed and no track made");
}
