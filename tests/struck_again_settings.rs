use bp::arp::{Arp, Articulation};
use bp::core::Params;
use bp::core::params::{Envelope, Osc};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, VELOCITY};
use support::{AUDIBLE, FRAMES_PER_BEAT, SAMPLE_RATE, SILENT, core_layer, midi, peak_of, song_render};

const KEY: u8 = 84;
const MONO: usize = 1;
const POLY: usize = 16;
const LEVEL: f64 = 0.3;
const ATTACK_MS: f64 = 40.0;
const DECAY_MS: f64 = 40.0;
const SUSTAIN: f64 = 0.5;
const RELEASE_MS: f64 = 1.0;
const HELD_PAST: f32 = 0.5;
const CLIP_BEATS: i32 = 4;
const HEARD_BEATS: f64 = 3.0;
const QUIET_FROM: f64 = 2.5;
const LAST_MS: f64 = 20.0;
const DIP_MS: [f64; 2] = [2.0, 4.0];
const RAN_ON: f64 = 1.25;
const ATTACKED: f64 = 1.6;
const DIPPED: f64 = 0.5;
const KEPT: f64 = 0.8;

fn patch(voices: usize, retrigger: bool, fresh: bool) -> Params {
    let mut patch = Params::DEFAULT;
    patch.voices = voices;
    patch.fresh = fresh;
    patch.mono.retrigger = retrigger;
    patch.osc1 = Osc { levels: [0.0, 0.0, 0.0, 1.0], ..Osc::with_level(1.0) };
    patch.amp = Envelope { attack_ms: ATTACK_MS, decay_ms: DECAY_MS, sustain: SUSTAIN, release_ms: RELEASE_MS, ..Envelope::DEFAULT };
    patch
}

fn note(start: f32, length: f32) -> Note {
    Note { pitch: KEY, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn at(beat: f64, ms: f64) -> usize {
    (beat * FRAMES_PER_BEAT + ms * SAMPLE_RATE / 1000.0).round() as usize
}

fn struck_again(patch: Params) -> Vec<f32> {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, patch))];
    let notes = vec![note(0.0, 1.0 + HELD_PAST), note(1.0, 1.0)];
    project.tracks[0].clips.push(Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes, file: None });
    let [out, _] = song_render(&project, at(HEARD_BEATS, 0.0));
    out
}

fn fault(what: &str, out: &[f32], attacks: bool, from_silence: bool) -> Option<String> {
    let before = f64::from(peak_of(&out[at(1.0, -LAST_MS)..at(1.0, 0.0)]));
    let rise = f64::from(peak_of(&out[at(1.0, 0.0)..at(1.0, ATTACK_MS + DECAY_MS)])) / before;
    let dip = f64::from(peak_of(&out[at(1.0, DIP_MS[0])..at(1.0, DIP_MS[1])])) / before;
    let (last, left) = (peak_of(&out[at(2.0, -LAST_MS)..at(2.0, 0.0)]), peak_of(&out[at(QUIET_FROM, 0.0)..]));
    let shaped = if attacks { rise > ATTACKED } else { rise < RAN_ON };
    let started = if from_silence { dip < DIPPED } else { dip > KEPT };
    (!shaped || !started || last < AUDIBLE || left >= SILENT)
        .then(|| format!("{what}: a peak of {rise:.2} of the level before beat 1 in the {} ms after it and {dip:.2} from {} to {} ms in, a peak of {last} just before beat 2 and {left} from beat {QUIET_FROM}", ATTACK_MS + DECAY_MS, DIP_MS[0], DIP_MS[1]))
}

#[test]
fn a_held_pitch_struck_again_through_a_plain_midi_row_attacks_a_mono_core_again_only_with_retrigger_on() {
    let faults: Vec<String> = [("Retrigger on", true), ("Retrigger off", false)].into_iter().filter_map(|(what, retrigger)| fault(what, &struck_again(patch(MONO, retrigger, false)), retrigger, false)).collect();
    assert!(
        faults.is_empty(),
        "wanted pitch {KEY} held from beat 0 to {} and struck again on beat 1 through a MIDI row with its arp off, on a mono Core, to attack again from its sustain with Retrigger on and run on at its sustain with Retrigger off, in one voice either way, sounding to beat 2 with nothing after, got {faults:#?}",
        1.0 + HELD_PAST
    );
}

#[test]
fn a_held_pitch_struck_again_through_a_plain_midi_row_takes_a_new_voice_on_a_poly_core_only_with_fresh_voice_on() {
    let faults: Vec<String> = [("Fresh Voice on", true), ("Fresh Voice off", false)].into_iter().filter_map(|(what, fresh)| fault(what, &struck_again(patch(POLY, false, fresh)), true, fresh)).collect();
    assert!(
        faults.is_empty(),
        "wanted pitch {KEY} held from beat 0 to {} and struck again on beat 1 through a MIDI row with its arp off, on a 16 voice Core, to start a new voice from silence as the sounding one lets go with Fresh Voice on and attack the sounding voice again from its sustain with it off, sounding to beat 2 with nothing after, got {faults:#?}",
        1.0 + HELD_PAST
    );
}
