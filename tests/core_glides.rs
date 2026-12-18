use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::params::Envelope;
use bp::core::{FilterMode, FilterShape, Params, Wave};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use std::f64::consts::PI;
use support::{BLOCK, FRAMES_PER_BEAT, SAMPLE_RATE, amplitude, beat_frame, core_layer, midi, peak_of};

const PITCH: u8 = 45;
const LEVEL: f64 = 0.25;
const QUIETER: f64 = 0.125;
const BEATS: i32 = 16;
const CHANGE: usize = 96 * BLOCK;
const WINDOW: usize = 2400;
const HEARD: usize = CHANGE + 8 * WINDOW;
const LEVEL_GLIDE: usize = 240;
const DIP: usize = 480;
const CREST: f32 = 0.5;
const CLOSE: f32 = 1e-6;
const CUTOFF_HZ: f64 = 400.0;
const GAP_BEAT: f64 = 1.5;
const SECOND_NOTE: f32 = 2.0;
const CHORD: [(u8, f32); 3] = [(45, 2.0), (52, 3.0), (57, 4.0)];
const HELD_TO: f32 = 3.0;
const BEFORE_END: (f64, f64) = (0.3, 0.05);
const AFTER_END: (f64, f64) = (0.05, 0.3);
const SOUNDING: f64 = 0.5;
const ENDED: f64 = 0.01;
const POOL: usize = 32;
const STACK: usize = 4;
const FIRST_CHORD: [u8; 8] = [24, 26, 28, 29, 31, 33, 35, 36];
const SECOND_CHORD: [u8; 8] = [25, 27, 30, 32, 34, 37, 39, 40];
const STEAL_BEAT: f32 = 1.0;
const ATTACK_MS: f64 = 5.0;

struct Session {
    audio: Audio,
    renderer: Renderer,
    out: [Vec<f32>; 2],
}

impl Session {
    fn playing(project: &Project) -> Session {
        let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
        renderer.patient();
        renderer.start_workers(0, || None);
        audio.sync(project, None, &[], &[]);
        audio.play(0.0);
        Session { audio, renderer, out: [Vec::new(), Vec::new()] }
    }

    fn to(&mut self, frame: usize) {
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        while self.out[0].len() < frame {
            let n = BLOCK.min(frame - self.out[0].len());
            self.renderer.render(&mut l[..n], &mut r[..n]);
            self.out[0].extend_from_slice(&l[..n]);
            self.out[1].extend_from_slice(&r[..n]);
        }
    }
}

fn heard_to(first: &Project, edits: &[(usize, &Project)], until: usize) -> [Vec<f32>; 2] {
    let mut session = Session::playing(first);
    for (at, project) in edits {
        session.to(*at);
        session.audio.sync(project, None, &[], &[]);
    }
    session.to(until);
    session.out
}

fn heard(first: &Project, edits: &[(usize, &Project)]) -> [Vec<f32>; 2] {
    heard_to(first, edits, HEARD)
}

fn sine() -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.phase_random = 0.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn filtered(shape: FilterShape) -> Params {
    let mut patch = sine();
    patch.filter.on = true;
    patch.filter.mode = FilterMode::Svf;
    patch.filter.shape = shape;
    patch.filter.cutoff_hz = CUTOFF_HZ;
    patch
}

fn note(pitch: u8, start: f32, length: f32) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn song(patch: Params, level: f64, notes: Vec<Note>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let track = &mut project.tracks[0];
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(level, patch))];
    track.clips = vec![Clip { start: 0, length: BEATS * TICKS_PER_BEAT, label: String::new(), notes, file: None }];
    project.seed();
    project.identify();
    project
}

fn held(patch: Params) -> Project {
    song(patch, LEVEL, vec![note(PITCH, 0.0, BEATS as f32)])
}

fn repatched(project: &Project, patch: Params) -> Project {
    let mut edited = project.clone();
    if let Row::Core(layer) = &mut edited.tracks[0].rack[1] {
        layer.patch = patch;
    }
    edited
}

fn leveled(project: &Project, level: f64) -> Project {
    let mut edited = project.clone();
    if let Row::Core(layer) = &mut edited.tracks[0].rack[1] {
        layer.level = level;
    }
    edited
}

fn dipped(at: usize) -> f32 {
    if at == 0 {
        0.0
    } else if at >= DIP {
        1.0
    } else {
        (0.5 - 0.5 * (PI * at as f64 / DIP as f64).cos()) as f32
    }
}

fn steepest(samples: &[f32]) -> f32 {
    samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

fn assert_no_click(out: &[f32], change: usize, settled: usize, what: &str) {
    let crest = out[change].abs() / peak_of(&out[change - WINDOW..change]);
    assert!(crest > CREST, "{what}: wanted the change at frame {change} to land near a crest, where a step would show, got {crest:.3} of its peak");
    let steady = steepest(&out[change - WINDOW..change]).max(steepest(&out[settled..settled + WINDOW]));
    let (across, at) = (change - 1..settled).map(|frame| ((out[frame + 1] - out[frame]).abs(), frame + 1)).fold((0.0f32, change), |most, next| if next.0 > most.0 { next } else { most });
    assert!(across <= steady, "{what}: wanted no sample-to-sample jump from frame {change} to {settled} larger than the steady sound's largest, {steady}, got {across} at frame {at}");
}

fn assert_same_from(got: &[f32], wanted: &[f32], from: usize, what: &str) {
    let apart = (from..got.len().min(wanted.len())).find(|&frame| got[frame] != wanted[frame]);
    assert!(apart.is_none() && got.len() == wanted.len(), "{what}: wanted the output sample for sample as wanted from frame {from}, first apart at frame {apart:?}: got {:?} wanted {:?}", apart.map(|at| got[at]), apart.map(|at| wanted[at]));
}

fn assert_until(got: &[f32], wanted: &[f32], until: usize, what: &str) {
    let apart = (0..until).find(|&frame| got[frame] != wanted[frame]);
    assert!(apart.is_none(), "{what}: wanted the output sample for sample as wanted up to frame {until}, first apart at frame {apart:?}");
}

fn hz(pitch: u8) -> f64 {
    440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2()
}

fn span(beat: f64, (from, to): (f64, f64)) -> std::ops::Range<usize> {
    ((beat + from) * FRAMES_PER_BEAT).round() as usize..((beat + to) * FRAMES_PER_BEAT).round() as usize
}

fn assert_ends_on_its_key(out: &[f32], pitch: u8, end: f32, sounding: f64, what: &str) {
    let end = f64::from(end);
    let before = amplitude(&out[span(end, (-BEFORE_END.0, -BEFORE_END.1))], hz(pitch));
    let after = amplitude(&out[span(end, AFTER_END)], hz(pitch));
    assert!(before > SOUNDING * sounding && after < ENDED * sounding, "{what}: wanted pitch {pitch} sounding up to its key's end on beat {end} and gone after it, got {before:.5} before and {after:.5} after, against {sounding:.5} before the switch");
}

#[test]
fn a_core_level_set_while_playing_glides_without_a_jump_and_settles_as_one_set_before_play() {
    let loud = held(sine());
    let quiet = leveled(&loud, QUIETER);
    let (steady, changed) = (heard(&quiet, &[]), heard(&loud, &[(CHANGE, &quiet)]));
    for channel in 0..2 {
        assert_until(&changed[channel], &heard(&loud, &[])[channel], CHANGE, "before the level moves");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + LEVEL_GLIDE + BLOCK, "after the 5 ms glide, the level set from the start");
    }
    assert_no_click(&changed[0], CHANGE, CHANGE + LEVEL_GLIDE + BLOCK, "a Core's LEVEL halved");
}

#[test]
fn a_core_level_set_before_play_pours_at_that_level_from_the_first_sample() {
    let loud = held(sine());
    let (full, half) = (heard(&loud, &[]), heard(&leveled(&loud, QUIETER), &[]));
    for channel in 0..2 {
        let apart = (0..HEARD).find(|&frame| half[channel][frame].to_bits() != (full[channel][frame] * 0.5).to_bits());
        assert!(apart.is_none(), "wanted a Core at LEVEL {QUIETER} to play exactly half of one at {LEVEL} from the first sample, first apart at frame {apart:?}");
    }
}

#[test]
fn a_filter_mode_changed_mid_note_dips_480_frames_to_exactly_zero_and_rises_480_without_a_jump() {
    let low = held(filtered(FilterShape::LowPass));
    let high = repatched(&low, filtered(FilterShape::HighPass));
    let (before, changed) = (heard(&low, &[]), heard(&low, &[(CHANGE, &high)]));
    for channel in 0..2 {
        assert_until(&changed[channel], &before[channel], CHANGE, "before the switch");
        let off = (0..DIP - 1).map(|frame| (changed[channel][CHANGE + frame] - before[channel][CHANGE + frame] * dipped(DIP - 1 - frame)).abs()).fold(0.0f32, f32::max);
        assert!(off <= CLOSE, "wanted the old filter's sound to fall by 480 frames of raised cosine, got {off} off");
        assert!(changed[channel][CHANGE + DIP - 1] == 0.0, "wanted the frame at the dip's bottom, the new mode's first, exactly zero, got {}", changed[channel][CHANGE + DIP - 1]);
    }
    let quiet = peak_of(&changed[0][CHANGE + 2 * DIP + WINDOW..CHANGE + 2 * DIP + 2 * WINDOW]);
    assert!(quiet < 0.5 * peak_of(&before[0][CHANGE - WINDOW..CHANGE]), "wanted the high-pass heard after the dip, quieter on the low sine, got {quiet}");
    assert_no_click(&changed[0], CHANGE, CHANGE + 2 * DIP + WINDOW, "the filter switched from low-pass to high-pass mid-note");
}

#[test]
fn a_wave_slot_or_oscillator_switched_where_it_is_not_heard_applies_at_once_and_leaves_the_sound_sample_for_sample() {
    let plain = held(sine());
    let mut slot = sine();
    slot.osc1.shapes[0] = Wave::Square;
    let mut silent = sine();
    silent.osc2.shapes = [Wave::Triangle; 4];
    silent.osc2.sync = true;
    let unchanged = heard(&plain, &[]);
    for (what, patch) in [("a level 0 wave slot of the heard oscillator given another shape", slot), ("the level 0 second oscillator given other shapes and HARD SYNC", silent)] {
        let changed = heard(&plain, &[(CHANGE, &repatched(&plain, patch))]);
        for channel in 0..2 {
            assert_same_from(&changed[channel], &unchanged[channel], 0, what);
        }
    }
}

#[test]
fn a_filter_mode_changed_with_no_voice_sounding_applies_at_once_and_the_next_note_plays_as_one_set_before_play() {
    let notes = vec![note(PITCH, 0.0, 1.0), note(PITCH, SECOND_NOTE, 1.0)];
    let low = song(filtered(FilterShape::LowPass), LEVEL, notes.clone());
    let high = repatched(&low, filtered(FilterShape::HighPass));
    let gap = (GAP_BEAT * FRAMES_PER_BEAT) as usize / BLOCK * BLOCK;
    let (steady, changed) = (heard(&high, &[]), heard(&low, &[(gap, &high)]));
    let silent = peak_of(&changed[0][gap - BLOCK..gap + BLOCK]);
    assert!(silent == 0.0, "wanted the switch to land in silence, got a peak of {silent}");
    for channel in 0..2 {
        assert_same_from(&changed[channel], &steady[channel], beat_frame(SECOND_NOTE as usize), "from the next note, the high-pass as set before play");
    }
}

#[test]
fn every_poly_note_sounding_when_voices_drops_to_one_ends_on_its_own_key() {
    let patch = sine();
    let chord = song(patch, LEVEL, CHORD.iter().map(|&(pitch, end)| note(pitch, 0.0, end)).collect());
    let mono = repatched(&chord, Params { voices: 1, ..patch });
    let until = span(f64::from(CHORD[2].1), AFTER_END).end + WINDOW;
    let out = heard_to(&chord, &[(CHANGE, &mono)], until);
    for &(pitch, end) in &CHORD {
        let sounding = amplitude(&out[0][CHANGE - WINDOW..CHANGE], hz(pitch));
        assert_ends_on_its_key(&out[0], pitch, end, sounding, "a poly chord with VOICES dropped to 1 under it");
    }
    let left = peak_of(&out[0][span(f64::from(CHORD[2].1), AFTER_END)]);
    assert!(f64::from(left) < ENDED * f64::from(peak_of(&out[0][..CHANGE])), "wanted nothing hanging after the last key's end, got a peak of {left}");
}

#[test]
fn a_mono_note_sounding_when_voices_rises_ends_on_its_own_key() {
    let patch = Params { voices: 1, ..sine() };
    let mono = song(patch, LEVEL, vec![note(PITCH, 0.0, HELD_TO)]);
    let poly = repatched(&mono, Params { voices: 16, ..patch });
    let until = span(f64::from(HELD_TO), AFTER_END).end + WINDOW;
    let out = heard_to(&mono, &[(CHANGE, &poly)], until);
    let sounding = amplitude(&out[0][CHANGE - WINDOW..CHANGE], hz(PITCH));
    assert_ends_on_its_key(&out[0], PITCH, HELD_TO, sounding, "a mono note with VOICES raised to 16 under it");
}

#[test]
fn a_second_chord_stealing_a_full_pool_of_stacked_voices_cuts_none_of_them() {
    let patch = Params { voices: POOL, stack: STACK, stack_cents: 0.0, amp: Envelope { attack_ms: ATTACK_MS, ..sine().amp }, ..sine() };
    let first: Vec<Note> = FIRST_CHORD.iter().map(|&pitch| note(pitch, 0.0, 4.0)).collect();
    let second: Vec<Note> = SECOND_CHORD.iter().map(|&pitch| note(pitch, STEAL_BEAT, 2.0)).collect();
    let lone = heard_to(&song(patch, LEVEL, vec![note(FIRST_CHORD[0], 0.0, 4.0)]), &[], beat_frame(1));
    let copy = peak_of(&lone[0]) / STACK as f32;
    let out = heard_to(&song(patch, LEVEL, first.into_iter().chain(second).collect()), &[], beat_frame(2));
    let steal = beat_frame(1);
    let (bend, at) = (steal - BLOCK..steal + WINDOW).map(|frame| ((out[0][frame + 1] - 2.0 * out[0][frame] + out[0][frame - 1]).abs(), frame)).fold((0.0f32, steal), |most, next| if next.0 > most.0 { next } else { most });
    assert!(bend < copy, "wanted every stacked voice the second chord steals faded through its release, so no frame bends by as much as one copy's {copy}, got {bend} at frame {at}");
}
