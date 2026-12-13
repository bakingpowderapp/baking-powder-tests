use bp::arp::{Articulation, Join, MidiRow};
use bp::core::Params;
use bp::core::params::{Envelope, Osc};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use support::{FRAMES_PER_BEAT, SAMPLE_RATE, SILENT, WINDOW, amplitude, beat_frame, core_layer, peak_of, song_render};

const MONO: usize = 1;
const POLY: usize = 16;
const C: u8 = 72;
const E: u8 = 76;
const G: u8 = 79;
const B: u8 = 83;
const D: u8 = 86;
const SHARPS: [u8; 5] = [1, 3, 6, 8, 10];
const UP: i8 = 2;
const HALF_STEP: i8 = 1;
const CLIP_BEATS: i32 = 4;
const HEARD_BEATS: usize = 3;
const QUIET_FROM: f64 = 2.5;
const ATTACK_MS: f64 = 50.0;
const DECAY_MS: f64 = 50.0;
const SUSTAIN: f64 = 0.5;
const RELEASE_MS: f64 = 1.0;
const SPAN: usize = 2_400;
const BEFORE_MS: f64 = 20.0;
const SETTLED_MS: f64 = 60.0;
const TURNED_MS: f64 = 5.0;
const AFTER_MS: f64 = 200.0;
const NO_NEW_PEAK: f64 = 1.25;
const SOUNDING: f64 = 0.5;
const GONE: f64 = 0.05;
const UNDER_A_FRAME: f32 = 1e-6;
const THREE_QUARTERS_OF_A_FRAME: f32 = (0.75 / FRAMES_PER_BEAT) as f32;

struct Heard {
    out: Vec<f32>,
    from: Vec<u8>,
    to: Vec<u8>,
}

fn patch(voices: usize) -> Params {
    let mut patch = Params::DEFAULT;
    patch.voices = voices;
    patch.osc1 = Osc { levels: [0.0, 0.0, 0.0, 1.0], ..Osc::with_level(1.0) };
    patch.amp = Envelope { attack_ms: ATTACK_MS, decay_ms: DECAY_MS, sustain: SUSTAIN, release_ms: RELEASE_MS, ..Envelope::DEFAULT };
    patch
}

fn note(pitch: u8, start: f32, length: f32, join: Join) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation { join, ..Articulation::PLAIN } }
}

fn tied(from: &[u8], to: &[u8], top_down: bool) -> Vec<Note> {
    let mut notes: Vec<Note> = from.iter().map(|&pitch| note(pitch, 0.0, 1.0, Join::Play)).chain(to.iter().map(|&pitch| note(pitch, 1.0, 1.0, Join::Tie))).collect();
    if top_down {
        notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(b.pitch.cmp(&a.pitch)));
    }
    notes
}

fn heard_pitch(row: &MidiRow, pitch: u8) -> u8 {
    let moved = pitch.saturating_add_signed(row.transpose);
    if row.force_key && SHARPS.contains(&(moved % 12)) { moved + 1 } else { moved }
}

fn played(row: MidiRow, voices: usize, notes: Vec<Note>) -> Vec<f32> {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![Row::Midi(row), Row::Core(core_layer(1.0, patch(voices)))];
    project.tracks[0].clips.push(Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes, file: None });
    let [left, _] = song_render(&project, beat_frame(HEARD_BEATS));
    left
}

fn heard(row: MidiRow, voices: usize, from: &[u8], to: &[u8], top_down: bool) -> Heard {
    let out = played(row, voices, tied(from, to, top_down));
    Heard { out, from: from.iter().map(|&pitch| heard_pitch(&row, pitch)).collect(), to: to.iter().map(|&pitch| heard_pitch(&row, pitch)).collect() }
}

fn hz(pitch: u8) -> f64 {
    440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2()
}

fn ms(ms: f64) -> usize {
    (ms * SAMPLE_RATE / 1000.0).round() as usize
}

fn held_level(out: &[f32], pitch: u8) -> f64 {
    let end = beat_frame(1) - ms(BEFORE_MS);
    amplitude(&out[end - SPAN..end], hz(pitch))
}

fn level_after(out: &[f32], pitch: u8) -> f64 {
    amplitude(&out[beat_frame(1) + ms(SETTLED_MS)..beat_frame(2) - ms(BEFORE_MS)], hz(pitch))
}

fn rise(out: &[f32], pitch: u8) -> (usize, f64) {
    let held = held_level(out, pitch);
    let first = beat_frame(1) + ms(TURNED_MS);
    (first..first + ms(AFTER_MS)).step_by(WINDOW).map(|at| (at, amplitude(&out[at..at + SPAN], hz(pitch)) / held)).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((first, f64::NAN))
}

fn sustain(out: &[f32]) -> f64 {
    f64::from(peak_of(&out[beat_frame(1) - ms(BEFORE_MS)..beat_frame(1)]))
}

fn loudest_after_tie(out: &[f32]) -> (usize, f64) {
    let held = sustain(out);
    let beat = beat_frame(1);
    (beat..beat + ms(AFTER_MS)).step_by(WINDOW).map(|at| (at, f64::from(peak_of(&out[at..at + WINDOW])) / held)).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((beat, f64::NAN))
}

fn left_sounding(out: &[f32]) -> f32 {
    peak_of(&out[(QUIET_FROM * FRAMES_PER_BEAT) as usize..])
}

fn poly_faults(heard: &Heard) -> Vec<String> {
    let Heard { out, from, to } = heard;
    let reference = held_level(out, from[0]);
    let mut faults = Vec::new();
    for &pitch in to {
        let level = level_after(out, pitch);
        if level < SOUNDING * reference {
            faults.push(format!("pitch {pitch} at {level:.4} between beats 1 and 2, under {SOUNDING} of the {reference:.4} the first chord held"));
        }
        if from.contains(&pitch) {
            let (at, peak) = rise(out, pitch);
            if peak > NO_NEW_PEAK {
                faults.push(format!("pitch {pitch} rose to {peak:.3} times its held level in the window from frame {at}, a new attack"));
            }
        }
    }
    for &pitch in from.iter().filter(|pitch| !to.contains(pitch)) {
        let level = level_after(out, pitch);
        if level > GONE * reference {
            faults.push(format!("pitch {pitch} still at {level:.4} between beats 1 and 2"));
        }
    }
    let left = left_sounding(out);
    if left >= SILENT {
        faults.push(format!("a peak of {left} from beat {QUIET_FROM}, after the tied chord ended on beat 2"));
    }
    faults
}

fn carried_faults(heard: &Heard) -> Vec<String> {
    let Heard { out, from, to } = heard;
    let held = sustain(out);
    let mut faults = Vec::new();
    let (at, loudest) = loudest_after_tie(out);
    if loudest > NO_NEW_PEAK {
        faults.push(format!("a peak of {loudest:.3} times the sustain {held:.4} in the window from frame {at}, a new attack"));
    }
    let (end, heard_to) = (beat_frame(2), to.iter().map(|&pitch| level_after(out, pitch)).fold(0.0, f64::max));
    let last = f64::from(peak_of(&out[end - ms(BEFORE_MS)..end]));
    if heard_to < SOUNDING * held || last < SOUNDING * held {
        faults.push(format!("the second chord's loudest pitch at {heard_to:.4} and a peak of {last:.4} just before beat 2, under {SOUNDING} of the sustain {held:.4}"));
    }
    for &pitch in from.iter().filter(|pitch| !to.contains(pitch)) {
        let level = level_after(out, pitch);
        if level > GONE * held {
            faults.push(format!("pitch {pitch} still at {level:.4} between beats 1 and 2"));
        }
    }
    let left = left_sounding(out);
    if left >= SILENT {
        faults.push(format!("a peak of {left} from beat {QUIET_FROM}, after the tied chord ended on beat 2"));
    }
    faults
}

fn chords() -> [(&'static [u8], &'static [u8]); 5] {
    [(&[C, E], &[E, G]), (&[C, E, G], &[E, G, B]), (&[C, E, G, B], &[E, G, B, D]), (&[E, G, B], &[C, E, G]), (&[E, G, B, D], &[C, E, G, B])]
}

fn rows() -> [(&'static str, MidiRow); 4] {
    [
        ("a plain row", MidiRow::DEFAULT),
        ("a row transposed up 2", MidiRow { transpose: UP, ..MidiRow::DEFAULT }),
        ("a row snapped to C major", MidiRow { force_key: true, ..MidiRow::DEFAULT }),
        ("a row transposed up 1 and snapped to C major", MidiRow { transpose: HALF_STEP, force_key: true, ..MidiRow::DEFAULT }),
    ]
}

fn sharps() -> [(&'static [u8], &'static [u8]); 2] {
    [(&[C + 1, E - 1, G - 1], &[E - 1, G - 1, B - 1]), (&[E - 1, G - 1, B - 1], &[C + 1, E - 1, G - 1])]
}

fn every_tie(voices: usize, faults: fn(&Heard) -> Vec<String>) -> Vec<String> {
    let mut found = Vec::new();
    for (what, row) in rows() {
        let snapped = if row.force_key && row.transpose == 0 { sharps().to_vec() } else { Vec::new() };
        for (from, to) in chords().into_iter().chain(snapped) {
            for top_down in [false, true] {
                let heard = heard(row, voices, from, to, top_down);
                let written = if top_down { "written top down" } else { "written bottom up" };
                found.extend(faults(&heard).into_iter().map(|fault| format!("{from:?} tied into {to:?} {written} on {what}, heard as {:?} into {:?}: {fault}", heard.from, heard.to)));
            }
        }
    }
    found
}

#[test]
fn every_pitch_of_a_chord_tied_into_one_sharing_its_pitches_sounds_and_the_shared_ones_hold_with_no_new_attack() {
    let faults = every_tie(POLY, poly_faults);
    assert!(faults.is_empty(), "wanted each chord of 2 to 4 notes tied on beat 1 into one sharing its pitches, up or down, on a {POLY} voice Core, to sound every pitch of the second chord to beat 2, hold the shared ones with no new attack, drop the rest and leave nothing after, got {faults:#?}");
}

#[test]
fn a_chord_tied_into_one_sharing_its_pitches_carries_on_a_mono_core_with_no_new_attack_until_its_end() {
    let faults = every_tie(MONO, carried_faults);
    assert!(faults.is_empty(), "wanted each chord of 2 to 4 notes tied on beat 1 into one sharing its pitches, up or down, on a mono Core, to carry on at its sustain with no new attack on a pitch of the second chord until beat 2, then leave nothing, got {faults:#?}");
}

#[test]
fn two_notes_of_one_pitch_ending_where_one_ties_on_hand_their_voice_over_with_no_new_attack() {
    let mut faults = Vec::new();
    for voices in [MONO, POLY] {
        for (pitch, tie) in [(E, E), (C, G)] {
            for second in [0.0, 0.5] {
                let notes = vec![note(pitch, 0.0, 1.0, Join::Play), note(pitch, second, 1.0 - second, Join::Play), note(tie, 1.0, 1.0, Join::Tie)];
                let heard = Heard { out: played(MidiRow::DEFAULT, voices, notes), from: vec![pitch], to: vec![tie] };
                faults.extend(carried_faults(&heard).into_iter().map(|fault| format!("pitch {pitch} from beat 0 and from beat {second}, both to beat 1, tied into {tie} on {voices} voices: {fault}")));
            }
        }
    }
    assert!(faults.is_empty(), "wanted two notes of one pitch ending on beat 1, where a tie on that pitch or a new one starts, to hand the sounding note over to the tie with no new attack, sounding to beat 2 and nothing after, got {faults:#?}");
}

fn bridged(length: f32) -> Vec<String> {
    let mut faults = Vec::new();
    for voices in [MONO, POLY] {
        for (held, bridge, last) in [(C, E, G), (G, E, C), (E, E, E), (E, G, E)] {
            let notes = vec![note(held, 0.0, 1.0, Join::Play), note(bridge, 1.0, length, Join::Tie), note(last, 1.0 + length, 1.0 - length, Join::Tie)];
            let heard = Heard { out: played(MidiRow::DEFAULT, voices, notes), from: vec![held], to: vec![last] };
            faults.extend(carried_faults(&heard).into_iter().map(|fault| format!("pitch {held} tied on beat 1 into {bridge} {length} beats long, then into {last}, on {voices} voices: {fault}")));
        }
    }
    faults
}

#[test]
fn a_held_note_hands_over_through_a_tie_under_a_frame_long_to_the_tie_after_it_with_no_new_attack() {
    let faults = bridged(UNDER_A_FRAME);
    assert!(faults.is_empty(), "wanted a note held to beat 1, a tie there under a frame long and the tie after it to carry the note over to the last tie with no new attack, sounding to beat 2 and nothing after, got {faults:#?}");
}

#[test]
fn a_held_note_hands_over_through_a_tie_under_a_frame_long_ending_on_the_next_frame_to_the_tie_after_it_with_no_new_attack() {
    let faults = bridged(THREE_QUARTERS_OF_A_FRAME);
    assert!(faults.is_empty(), "wanted a note held to beat 1, a tie there {THREE_QUARTERS_OF_A_FRAME} beats long, ending on the frame after the one it starts on, and the tie after it to carry the note over to the last tie with no new attack on mono and {POLY} voice Cores, sounding to beat 2 and nothing after, got {faults:#?}");
}
