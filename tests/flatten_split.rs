use bp::app::{App, Event};
use bp::arp::Arp;
use bp::division::Division;
use bp::face::{CELL, PITCH, READOUT_ROWS};
use bp::flatten;
use bp::fx::Kind;
use bp::project::{Aim, Clip, LaneLfo, Node, Project, TICKS_PER_BEAT};
use support::{CORE_ROW, LEVEL, call, core, effect, face_rect, midi, painted};

const FLAT_BUTTON: (i32, i32) = (5, 12);
const DECAY: (&str, &str) = ("SPACE", "DECAY");
const OSC_LEVEL: (&str, &str) = ("OSC 1", "LEVEL");
const TRAVEL: f32 = 0.25;
const UPPER_AMOUNT: f64 = 0.5;
const LOWER_AMOUNT: f64 = 0.75;
const SECOND_MIDI: usize = 2;
const SECOND_CORE: usize = 3;
const REVERB: usize = 4;

fn project() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let track = &mut project.tracks[0];
    track.rack = vec![midi(Arp { on: true, rate: Division::Sixteenth, ..Arp::DEFAULT }), core(LEVEL), midi(Arp { on: true, rate: Division::Eighth, ..Arp::DEFAULT }), core(LEVEL), effect(Kind::Reverb)];
    track.clips.push(Clip::chord(0, String::from("chord"), &[60, 64, 67]));
    track.automation.set_node(&Aim::knob(REVERB, DECAY.0, DECAY.1), None, 0, Node { tick: TICKS_PER_BEAT, travel: TRAVEL, bend: 0.0 });
    for (row, amount) in [(CORE_ROW, UPPER_AMOUNT), (SECOND_CORE, LOWER_AMOUNT)] {
        let mut lfo = LaneLfo::blank(Aim::knob(row, OSC_LEVEL.0, OSC_LEVEL.1));
        lfo.amount = amount;
        track.automation.lfos.push(lfo);
    }
    project
}

fn open() -> App {
    let session = format!("{{\"project\":{},\"open\":{SECOND_MIDI},\"keyboard\":false}}", project().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    painted(&mut app);
    app.take_requests();
    app
}

fn press_cell(app: &mut App, (row, column): (i32, i32)) {
    let face = face_rect(&painted(app));
    let (x, y) = (face.x + column * PITCH + CELL / 2, face.y + (READOUT_ROWS + row) * PITCH + CELL / 2);
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
}

#[test]
fn flattening_the_lower_midi_row_of_two_each_over_its_own_core_is_refused_and_leaves_both_rows_their_lanes_and_the_reverb_where_they_were() {
    let project = project();
    assert_eq!(flatten::refusal(&project, 0, SECOND_MIDI), Some("Track has more than one Core"), "wanted the lower MIDI row's FLATTEN asleep on a track holding two Cores, with the words it shows, where it split the row onto a track of its own");
    let mut app = open();
    let before = call(&mut app, "read", "{}").text;
    press_cell(&mut app, FLAT_BUTTON);
    assert_eq!(call(&mut app, "read", "{}").text, before, "wanted FLATTEN on the lower MIDI row to leave the song as it was: no track made, both arps on, the reverb's decay curve and both Cores' LFOs where they were");
}
