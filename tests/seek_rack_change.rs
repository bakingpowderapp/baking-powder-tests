use bp::arp::{Arp, Articulation, MidiRow, Style};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::{Envelope, Osc};
use bp::division::Division;
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use support::{AUDIBLE, BLOCK, CHORD, FRAMES_PER_BEAT, SAMPLE_RATE, SILENT, amplitude, core_layer, midi, peak_of};

const KEY: u8 = 60;
const NEXT: u8 = 64;
const FIFTH: i8 = 7;
const OCTAVE: i8 = 12;
const HALF_STEP: i8 = 1;
const SHARPS: [u8; 5] = [1, 3, 6, 8, 10];
const CLIP_BEATS: i32 = 8;
const SEEKS: [(f64, f64); 2] = [(1.0, 3.0), (3.0, 1.0)];
const END: f64 = 4.0;
const HEARD_TO: f64 = 4.75;
const QUIET_FROM: f64 = 4.5;
const LEVEL: f64 = 0.3;
const BEFORE_MS: f64 = 50.0;
const SETTLED_MS: f64 = 30.0;
const AFTER_MS: f64 = 300.0;
const GONE: f64 = 0.05;
const ARP_SEEK: (f64, f64) = (1.0, 2.1);
const STEP_MS: f64 = 50.0;

fn patch() -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1 = Osc { levels: [0.0, 0.0, 0.0, 1.0], ..Osc::with_level(1.0) };
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn note(pitch: u8, start: f32, length: f32) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn playing(rows: Vec<Row>, notes: Vec<Note>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rows.into_iter().chain([Row::Core(core_layer(LEVEL, patch()))]).collect();
    project.tracks[0].clips.push(Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes, file: None });
    project.seed();
    project
}

fn rerowed(project: &Project, rows: Vec<Row>) -> Project {
    let mut edited = project.clone();
    let rack = &mut edited.tracks[0].rack;
    let core = rack.len() - 1;
    rack.splice(..core, rows);
    edited
}

fn timed(row: MidiRow, times: usize) -> Row {
    Row::Midi(MidiRow { times, ..row })
}

fn moved(row: &MidiRow, pitch: u8) -> u8 {
    let up = pitch.saturating_add_signed(row.transpose);
    if row.force_key && SHARPS.contains(&(up % 12)) { up + 1 } else { up }
}

fn heard_pitch(rows: &[Row], pitch: u8) -> u8 {
    rows.iter().fold(pitch, |pitch, row| match row {
        Row::Midi(midi) => (0..midi.times).fold(pitch, |pitch, _| moved(midi, pitch)),
        _ => pitch,
    })
}

fn frames_at(beat: f64) -> usize {
    (beat * FRAMES_PER_BEAT).round() as usize
}

fn ms(ms: f64) -> usize {
    (ms * SAMPLE_RATE / 1000.0).round() as usize
}

fn hz(pitch: u8) -> f64 {
    440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2()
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

fn sought(before: &Project, after: Option<&Project>, (at, to): (f64, f64), heard_to: f64) -> (Vec<f32>, usize) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(before, None, &[], &[]);
    audio.play(0.0);
    let mut out = Vec::new();
    render(&mut renderer, &mut out, frames_at(at));
    audio.play(to);
    if let Some(after) = after {
        audio.sync(after, None, &[], &[]);
    }
    let mark = out.len();
    render(&mut renderer, &mut out, frames_at(heard_to - to));
    (out, mark)
}

struct Change {
    what: &'static str,
    before: Vec<Row>,
    after: Vec<Row>,
    plays_on: bool,
}

fn changes() -> Vec<Change> {
    let fifth = MidiRow { transpose: FIFTH, ..MidiRow::DEFAULT };
    let snapped = MidiRow { transpose: HALF_STEP, force_key: true, ..MidiRow::DEFAULT };
    let change = |what, before, after, plays_on| Change { what, before, after, plays_on };
    vec![
        change("a row transposed up 7 raised from 1 to 2 times", vec![timed(fifth, 1)], vec![timed(fifth, 2)], true),
        change("a row transposed up 7 raised from 1 to 3 times", vec![timed(fifth, 1)], vec![timed(fifth, 3)], true),
        change("a row transposed up 1 and snapped raised from 1 to 2 times", vec![timed(snapped, 1)], vec![timed(snapped, 2)], true),
        change("a row transposed up 7 lowered from 2 to 1 time", vec![timed(fifth, 2)], vec![timed(fifth, 1)], true),
        change("a row transposed up 7 turned to an octave", vec![timed(fifth, 1)], vec![Row::Midi(MidiRow { transpose: OCTAVE, ..fifth })], true),
        change("a row transposed up 7 put over a plain one", vec![midi(Arp::DEFAULT)], vec![timed(fifth, 1), midi(Arp::DEFAULT)], false),
        change("a row transposed up 7 over a plain one taken out", vec![timed(fifth, 1), midi(Arp::DEFAULT)], vec![midi(Arp::DEFAULT)], false),
    ]
}

#[test]
fn a_note_sounding_at_a_seek_is_released_when_the_rack_changes_in_the_block_the_seek_lands_in() {
    let notes = vec![note(KEY, 0.0, 2.0), note(NEXT, 2.0, (END - 2.0) as f32)];
    let mut faults = Vec::new();
    for Change { what, before, after, plays_on } in changes() {
        for (at, to) in SEEKS {
            let was = playing(before.clone(), notes.clone());
            let then = rerowed(&was, after.clone());
            let (out, mark) = sought(&was, Some(&then), (at, to), HEARD_TO);
            let old = heard_pitch(&before, if at < 2.0 { KEY } else { NEXT });
            let held = amplitude(&out[mark - ms(BEFORE_MS)..mark], hz(old));
            let after_seek = &out[mark + ms(SETTLED_MS)..mark + ms(AFTER_MS)];
            let (left, sounding) = (amplitude(after_seek, hz(old)), peak_of(after_seek));
            let quiet = peak_of(&out[mark + frames_at(QUIET_FROM - to)..]);
            if held < f64::from(AUDIBLE) || left > GONE * held || (plays_on && sounding < AUDIBLE) || quiet >= SILENT {
                faults.push(format!("{what}, seeking at beat {at} to beat {to}: pitch {old} at {held:.4} before the seek and {left:.4} after it, a peak of {sounding} after it, and {quiet} from beat {QUIET_FROM}"));
            }
        }
    }
    assert!(faults.is_empty(), "wanted the note sounding at a seek released when its track's rack changes in the same audio block, the note under the playhead sounding on after it where the row only changes its times or transpose, and nothing left from beat {QUIET_FROM}, after the last note ends on beat {END}, got {faults:#?}");
}

#[test]
fn an_arp_rows_lead_in_still_sounds_when_its_times_change_in_the_block_a_seek_lands_in() {
    let arp = Arp { on: true, style: Style::Up, rate: Division::Eighth, ..Arp::DEFAULT };
    let notes: Vec<Note> = CHORD.iter().map(|&pitch| note(pitch, 0.0, END as f32)).collect();
    let row = MidiRow { arp, ..MidiRow::DEFAULT };
    let was = playing(vec![timed(row, 1)], notes);
    let then = rerowed(&was, vec![timed(row, 2)]);
    let (unchanged, mark) = sought(&was, None, ARP_SEEK, HEARD_TO);
    let (changed, _) = sought(&was, Some(&then), ARP_SEEK, HEARD_TO);
    let step = |out: &[f32]| CHORD.map(|pitch| amplitude(&out[mark..mark + ms(STEP_MS)], hz(pitch)));
    let (alone, joined) = (step(&unchanged), step(&changed));
    let loudest = |levels: [f64; 3]| (0..3).max_by(|&a, &b| levels[a].total_cmp(&levels[b])).map(|at| CHORD[at]);
    assert!(alone.iter().any(|level| *level > f64::from(AUDIBLE)), "wanted an arp seeked into the middle of a step sounding the step at once, got levels {alone:?} for {CHORD:?} over the first {STEP_MS} ms");
    assert!(loudest(joined) == loudest(alone) && joined.iter().zip(&alone).all(|(joined, alone)| (joined - alone).abs() <= GONE * alone.max(f64::from(AUDIBLE))), "wanted the arp whose times rise from 1 to 2 in the block a seek to beat {} lands in to sound its first {STEP_MS} ms as it does unchanged, levels {alone:?} for {CHORD:?}, got {joined:?}", ARP_SEEK.1);
    let quiet = peak_of(&changed[mark + frames_at(QUIET_FROM - ARP_SEEK.1)..]);
    assert!(quiet < SILENT, "wanted nothing left from beat {QUIET_FROM} after the arped chord ends on beat {END}, got a peak of {quiet}");
}
