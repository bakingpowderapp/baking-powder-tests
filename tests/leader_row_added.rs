use bp::arp::{Arp, Articulation, MidiRow, Style};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::{Envelope, Osc};
use bp::division::Division;
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use support::{AUDIBLE, BLOCK, FRAMES_PER_BEAT, SAMPLE_RATE, SILENT, amplitude, core_layer, midi, peak_of};

const LEADER: usize = 0;
const KEY: u8 = 60;
const FIFTH: i8 = 7;
const OCTAVE: f64 = 12.0;
const END: f32 = 2.0;
const CLIP_BEATS: i32 = 4;
const ADDED_AT: [f64; 2] = [0.5, 1.5];
const HEARD_BEATS: f64 = 3.0;
const QUIET_FROM: f64 = 2.5;
const LEVEL: f64 = 0.3;
const BEFORE_MS: f64 = 50.0;

fn core(tune: f64) -> Row {
    let mut patch = Params::DEFAULT;
    patch.osc1 = Osc { levels: [0.0, 0.0, 0.0, 1.0], tune, ..Osc::with_level(1.0) };
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    Row::Core(core_layer(LEVEL, patch))
}

fn led(last: Row) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[LEADER].rack = vec![last, core(0.0)];
    let held = Note { pitch: KEY, start: 0.0, length: END, velocity: VELOCITY, articulation: Articulation::PLAIN };
    project.tracks[LEADER].clips.push(Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![held], file: None });
    project.tracks.push(Track { follows: Some(LEADER), rack: vec![midi(Arp::DEFAULT), core(OCTAVE)], ..Track::blank() });
    project.seed();
    project
}

fn frames_at(beat: f64) -> usize {
    (beat * FRAMES_PER_BEAT).round() as usize
}

fn ms(ms: f64) -> usize {
    (ms * SAMPLE_RATE / 1000.0).round() as usize
}

fn hz(pitch: f64) -> f64 {
    440.0 * ((pitch - 69.0) / 12.0).exp2()
}

fn render(renderer: &mut Renderer, out: &mut Vec<f32>, frames: usize) {
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let end = out.len() + frames;
    while out.len() < end {
        let n = BLOCK.min(end - out.len());
        renderer.render(&mut l[..n], &mut r[..n]);
        out.extend_from_slice(&l[..n]);
    }
}

fn added_at(before: &Project, beat: f64, after: &Project) -> Vec<f32> {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(before, None, &[], &[]);
    audio.play(0.0);
    let mut out = Vec::new();
    render(&mut renderer, &mut out, frames_at(beat));
    audio.sync(after, None, &[], &[]);
    render(&mut renderer, &mut out, frames_at(HEARD_BEATS) - frames_at(beat));
    out
}

#[test]
fn a_following_track_leaves_nothing_sounding_when_a_row_unlike_its_leaders_last_midi_row_is_added_under_it() {
    let fifth = Row::Midi(MidiRow { transpose: FIFTH, ..MidiRow::DEFAULT });
    let arp = midi(Arp { on: true, style: Style::Up, rate: Division::Eighth, ..Arp::DEFAULT });
    let cases = [
        ("a plain row passing notes on added under one transposed up 7", fifth, midi(Arp::DEFAULT), KEY.saturating_add_signed(FIFTH)),
        ("a row transposed up 7 added under a plain one", midi(Arp::DEFAULT), fifth, KEY),
        ("an Up arp row added under a plain one", midi(Arp::DEFAULT), arp, KEY),
    ];
    let mut faults = Vec::new();
    for (what, last, added, sent) in cases {
        let before = led(last);
        let mut after = before.clone();
        after.tracks[LEADER].rack.insert(1, added);
        for beat in ADDED_AT {
            let out = added_at(&before, beat, &after);
            let mark = frames_at(beat);
            let held = amplitude(&out[mark - ms(BEFORE_MS)..mark], hz(f64::from(sent) + OCTAVE));
            let left = peak_of(&out[frames_at(QUIET_FROM)..]);
            if held < f64::from(AUDIBLE) || left >= SILENT {
                faults.push(format!("{what} at beat {beat}: the follower's pitch at {held:.4} just before and a peak of {left} from beat {QUIET_FROM}"));
            }
        }
    }
    assert!(faults.is_empty(), "wanted a track following one that holds pitch {KEY} to beat {END} to sound the note before a MIDI row unlike its leader's last is added under that row at beat 0.5 or 1.5, and nothing to sound from beat {QUIET_FROM}, got {faults:#?}");
}
