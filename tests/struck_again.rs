use bp::arp::{Arp, Articulation, MidiRow};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::{Envelope, Osc};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use support::{AUDIBLE, BLOCK, CHORD, FRAMES_PER_BEAT, SAMPLE_RATE, SILENT, beat_frame, core_layer, midi, peak_of, sent_notes, song_render};

const MONO: usize = 1;
const POLY: usize = 16;
const TICK: f32 = 1.0 / TICKS_PER_BEAT as f32;
const OVERLAPS: [f32; 3] = [TICK, 0.25, 0.75];
const KEY: u8 = 62;
const SHARP: u8 = 61;
const UP: i8 = 2;
const FURTHER_UP: i8 = 5;
const CLIP_BEATS: i32 = 4;
const HEARD_BEATS: f64 = 3.0;
const QUIET_FROM: f64 = 2.5;
const LAST_MS: f64 = 20.0;
const LEVEL: f64 = 0.3;
const LEADER: usize = 0;
const FOLLOWER: usize = 1;
const CHANGES: [f64; 2] = [0.25, 0.75];
const SEEKS_AT: [f64; 5] = [0.5, 0.99, 1.0005, 1.5, 1.9];
const SEEKS_TO: [f64; 3] = [0.0, 1.0, 1.5];

fn patch(voices: usize) -> Params {
    let mut patch = Params::DEFAULT;
    patch.voices = voices;
    patch.osc1 = Osc { levels: [0.0, 0.0, 0.0, 1.0], ..Osc::with_level(1.0) };
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn core(voices: usize) -> Row {
    Row::Core(core_layer(LEVEL, patch(voices)))
}

fn note(pitch: u8, start: f32, length: f32) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }
}

fn clip(notes: Vec<Note>) -> Clip {
    Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes, file: None }
}

fn playing(rack: Vec<Row>, notes: Vec<Note>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rack;
    project.tracks[0].clips.push(clip(notes));
    project
}

fn chained(rows: usize, voices: usize) -> Vec<Row> {
    std::iter::repeat_n(midi(Arp::DEFAULT), rows).chain([core(voices)]).collect()
}

fn led(leader: Vec<Note>, leader_rows: usize, own: Vec<Note>) -> Project {
    let mut project = playing(chained(leader_rows, POLY), leader);
    let clips = if own.is_empty() { Vec::new() } else { vec![clip(own)] };
    project.tracks.push(Track { follows: Some(LEADER), rack: chained(1, POLY), clips, ..Track::blank() });
    project
}

fn struck_again(overlap: f32) -> Vec<Note> {
    CHORD.iter().flat_map(|&pitch| [note(pitch, 0.0, 1.0 + overlap), note(pitch, 1.0, 1.0)]).collect()
}

fn frame(beat: f64) -> i64 {
    (beat * FRAMES_PER_BEAT).round() as i64
}

fn sent(project: &Project, track: usize, row: usize) -> Vec<(u8, i64, i64)> {
    let mut sent: Vec<(u8, i64, i64)> = sent_notes(project, track, row).iter().map(|note| (note.pitch, frame(note.start), frame(note.end))).collect();
    sent.sort_unstable_by_key(|&(pitch, start, _)| (start, pitch));
    sent
}

fn each_beat(pitches: &[u8], beats: &[(f64, f64)]) -> Vec<(u8, i64, i64)> {
    let mut wanted: Vec<(u8, i64, i64)> = beats.iter().flat_map(|&(start, end)| pitches.iter().map(move |&pitch| (pitch, frame(start), frame(end)))).collect();
    wanted.sort_unstable_by_key(|&(pitch, start, _)| (start, pitch));
    wanted
}

fn restruck_wanted() -> Vec<(u8, i64, i64)> {
    each_beat(&CHORD, &[(0.0, 1.0), (1.0, 2.0)])
}

fn frames_at(beat: f64) -> usize {
    (beat * FRAMES_PER_BEAT).round() as usize
}

fn quiet_from(out: &[f32], beat: f64) -> f32 {
    peak_of(&out[frames_at(beat)..])
}

fn last_of_beat_two(out: &[f32]) -> f32 {
    let end = beat_frame(2);
    peak_of(&out[end - (LAST_MS * SAMPLE_RATE / 1000.0) as usize..end])
}

fn opened(project: &Project) -> (Audio, Renderer) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], &[]);
    (audio, renderer)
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

fn changed_at(before: &Project, beat: f64, after: &Project) -> Vec<f32> {
    let (mut audio, mut renderer) = opened(before);
    audio.play(0.0);
    let mut out = Vec::new();
    render(&mut renderer, &mut out, frames_at(beat));
    audio.sync(after, None, &[], &[]);
    render(&mut renderer, &mut out, frames_at(HEARD_BEATS) - frames_at(beat));
    out
}

fn sounds_then_stops(out: &[f32], changed: f64) -> Option<String> {
    let at = frames_at(changed);
    let (before, left) = (peak_of(&out[at - BLOCK..at]), quiet_from(out, QUIET_FROM));
    (before < AUDIBLE || left >= SILENT).then(|| format!("a peak of {before} in the block before beat {changed} and {left} from beat {QUIET_FROM}"))
}

#[test]
fn a_chord_struck_again_while_it_still_sounds_plays_until_its_own_end_through_every_chained_row() {
    let wanted = restruck_wanted();
    let mut faults = Vec::new();
    for overlap in OVERLAPS {
        for rows in 1..=3 {
            let project = playing(chained(rows, POLY), struck_again(overlap));
            let got = sent(&project, 0, rows - 1);
            if got != wanted {
                faults.push(format!("held {overlap} beats past beat 1, through {rows} MIDI rows, the last sent {got:?}"));
            }
            for voices in [MONO, POLY] {
                let [out, _] = song_render(&playing(chained(rows, voices), struck_again(overlap)), frames_at(HEARD_BEATS));
                let (last, left) = (last_of_beat_two(&out), quiet_from(&out, QUIET_FROM));
                if last < AUDIBLE || left >= SILENT {
                    faults.push(format!("held {overlap} beats past beat 1, through {rows} MIDI rows on {voices} voices, a peak of {last} just before beat 2 and {left} from beat {QUIET_FROM}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "wanted C E G from beat 0 held past beat 1 and struck again on beat 1 sent as C E G to beat 1 then C E G to beat 2, as (pitch, first frame, last), {wanted:?}, and heard to beat 2 with nothing after, got {faults:#?}");
}

#[test]
fn a_following_track_plays_a_chord_its_leader_strikes_again_as_the_leader_sends_it() {
    let wanted = restruck_wanted();
    let mut faults = Vec::new();
    for overlap in OVERLAPS {
        for rows in 1..=2 {
            let project = led(struck_again(overlap), rows, Vec::new());
            let (leader, follower) = (sent(&project, LEADER, rows - 1), sent(&project, FOLLOWER, 0));
            if leader != wanted || follower != wanted {
                faults.push(format!("held {overlap} beats past beat 1 through {rows} leader rows: the leader sent {leader:?} and the follower {follower:?}"));
            }
            let [out, _] = song_render(&project, frames_at(HEARD_BEATS));
            let left = quiet_from(&out, QUIET_FROM);
            if left >= SILENT {
                faults.push(format!("held {overlap} beats past beat 1 through {rows} leader rows: a peak of {left} from beat {QUIET_FROM}"));
            }
        }
    }
    assert!(faults.is_empty(), "wanted a track following one that strikes C E G again on beat 1 while it still sounds to send just what its leader sends, {wanted:?}, and leave nothing sounding, got {faults:#?}");
}

#[test]
fn a_following_track_doubling_its_leaders_pitch_keeps_every_note_of_both() {
    let one = |start: f32, length: f32| note(KEY, start, length);
    let cases = [
        ("its leader's note ending on beat 1 under its own to beat 2", vec![one(0.0, 1.0)], vec![one(0.0, 2.0)], vec![(0.0, 2.0)]),
        ("its own note ending on beat 1 under its leader's to beat 2", vec![one(0.0, 2.0)], vec![one(0.0, 1.0)], vec![(0.0, 2.0)]),
        ("its leader's note ending on beat 1 where its own next note starts", vec![one(0.0, 1.0)], vec![one(0.0, 1.0), one(1.0, 1.0)], vec![(0.0, 1.0), (1.0, 2.0)]),
        ("its own note ending on beat 1 where its leader's next note starts", vec![one(0.0, 1.0), one(1.0, 1.0)], vec![one(0.0, 1.0)], vec![(0.0, 1.0), (1.0, 2.0)]),
        ("both playing the same two notes", vec![one(0.0, 1.0), one(1.0, 1.0)], vec![one(0.0, 1.0), one(1.0, 1.0)], vec![(0.0, 1.0), (1.0, 2.0)]),
        ("its own note struck again under its leader's", vec![one(0.0, 2.0)], vec![one(0.0, 1.0 + TICK), one(1.0, 0.5)], vec![(0.0, 1.0), (1.0, 2.0)]),
    ];
    let mut faults = Vec::new();
    for (what, leader, own, beats) in cases {
        let project = led(leader, 1, own);
        let (got, wanted) = (sent(&project, FOLLOWER, 0), each_beat(&[KEY], &beats));
        if got != wanted {
            faults.push(format!("{what}: wanted {wanted:?}, got {got:?}"));
        }
        let [out, _] = song_render(&project, frames_at(HEARD_BEATS));
        let (last, left) = (last_of_beat_two(&out), quiet_from(&out, QUIET_FROM));
        if last < AUDIBLE || left >= SILENT {
            faults.push(format!("{what}: a peak of {last} just before beat 2 and {left} from beat {QUIET_FROM}"));
        }
    }
    assert!(faults.is_empty(), "wanted a track following another on pitch {KEY}, with notes of its own on that pitch, to send every note of both to its end, as (pitch, first frame, last), heard to beat 2 with nothing after, got {faults:#?}");
}

#[test]
fn a_row_lets_go_of_the_pitch_it_struck_when_its_transpose_or_key_changes_while_the_note_sounds() {
    let up = |transpose: i8| MidiRow { transpose, ..MidiRow::DEFAULT };
    let snapped = |force_key: bool| MidiRow { force_key, ..MidiRow::DEFAULT };
    let changes = [("transposed up 2, then 5", up(UP), up(FURTHER_UP), KEY), ("unsnapped, then snapped to C major", snapped(false), snapped(true), SHARP), ("snapped to C major, then unsnapped", snapped(true), snapped(false), SHARP)];
    let mut faults = Vec::new();
    for (what, before, after, pitch) in changes {
        for (struck, notes) in [("once", vec![note(pitch, 0.0, 2.0)]), ("twice", vec![note(pitch, 0.0, 2.0), note(pitch, 0.5, 1.0)])] {
            for beat in CHANGES {
                let first = playing(vec![Row::Midi(before), core(POLY)], notes.clone());
                let mut then = first.clone();
                then.tracks[0].rack[0] = Row::Midi(after);
                let out = changed_at(&first, beat, &then);
                if let Some(fault) = sounds_then_stops(&out, beat) {
                    faults.push(format!("pitch {pitch} struck {struck} on a row {what} at beat {beat}: {fault}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "wanted a note held from beat 0 to 2, alone or struck again from 0.5 to 1.5, on a row whose transpose or key changes at beat 0.25 or 0.75, to sound before the change and leave nothing sounding from beat {QUIET_FROM}, got {faults:#?}");
}

#[test]
fn a_midi_row_taken_out_while_its_notes_sound_leaves_nothing_hanging() {
    let up = MidiRow { transpose: UP, ..MidiRow::DEFAULT };
    let snapped = MidiRow { force_key: true, ..MidiRow::DEFAULT };
    let racks = [
        ("a row transposed up 2 under a plain one", vec![midi(Arp::DEFAULT), Row::Midi(up), core(POLY)], KEY),
        ("a row transposed up 2 over a plain one", vec![Row::Midi(up), midi(Arp::DEFAULT), core(POLY)], KEY),
        ("a row snapped to C major under a plain one", vec![midi(Arp::DEFAULT), Row::Midi(snapped), core(POLY)], SHARP),
    ];
    let mut faults = Vec::new();
    for (what, rack, pitch) in racks {
        let removed = if matches!(&rack[0], Row::Midi(row) if *row != MidiRow::DEFAULT) { 0 } else { 1 };
        for (struck, notes) in [("once", vec![note(pitch, 0.0, 2.0)]), ("twice", vec![note(pitch, 0.0, 2.0), note(pitch, 0.5, 1.0)]), ("again after", vec![note(pitch, 0.0, 1.0 + TICK), note(pitch, 1.0, 1.0)])] {
            for beat in CHANGES {
                let before = playing(rack.clone(), notes.clone());
                let mut after = before.clone();
                after.tracks[0].rack.remove(removed);
                let out = changed_at(&before, beat, &after);
                if let Some(fault) = sounds_then_stops(&out, beat) {
                    faults.push(format!("pitch {pitch} struck {struck}, taking out {what} at beat {beat}: {fault}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "wanted notes sounding through a MIDI row taken out of the rack at beat 0.25 or 0.75 to leave nothing sounding from beat {QUIET_FROM}, got {faults:#?}");
}

#[test]
fn nothing_hangs_after_seeking_through_notes_struck_again() {
    let mut faults = Vec::new();
    for rows in 1..=2 {
        let notes: Vec<Note> = struck_again(TICK).into_iter().chain([note(KEY, 0.0, 2.0), note(KEY, 0.5, 1.0)]).collect();
        let project = playing(chained(rows, POLY), notes);
        for at in SEEKS_AT {
            for to in SEEKS_TO {
                let (mut audio, mut renderer) = opened(&project);
                audio.play(0.0);
                let mut out = Vec::new();
                render(&mut renderer, &mut out, frames_at(at));
                audio.play(to);
                let mark = out.len();
                render(&mut renderer, &mut out, frames_at(HEARD_BEATS - to));
                let left = peak_of(&out[mark + frames_at(QUIET_FROM - to)..]);
                if left >= SILENT {
                    faults.push(format!("through {rows} MIDI rows, seeking at beat {at} to beat {to}: a peak of {left} from beat {QUIET_FROM}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "wanted C E G struck again on beat 1 a tick before its first strikes end, and pitch {KEY} struck again under itself, to leave nothing sounding from beat {QUIET_FROM} after any seek, got {faults:#?}");
}
