use bp::arp::{Arp, Articulation, Join};
use bp::audio::Audio;
use bp::core::Params;
use bp::project::{Clip, Note, Project, Row, VELOCITY, ticks};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{AUDIBLE, BLOCK, FRAMES_PER_BEAT, SAMPLE_RATE, SILENT, beat_frame, core_layer, midi, peak_of, sent_notes, song_render};

const LOOP_BEATS: f64 = 4.0;
const LAST_OFFSET: usize = 600;
const OFFSET_STRIDE: usize = 7;
const SEEK_TO: f64 = 2.5;
const BLOCKS_AFTER_SEEK: usize = 20;
const SETTLE_SECONDS: f64 = 0.1;
const LISTEN_SECONDS: f64 = 0.5;
const ONE_FRAME: f32 = (1.0 / FRAMES_PER_BEAT) as f32;
const UNDER_A_FRAME: f32 = 1e-6;
const SLOPPY: f32 = 5e-4;
const HAIR: f32 = 1e-7;
const JOINS: [Join; 2] = [Join::Tie, Join::Slide];

fn project() -> Project {
    let notes = vec![
        Note { pitch: 60, start: 0.0, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
        Note { pitch: 64, start: 0.0, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
        Note { pitch: 67, start: 0.5, length: 2.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
        Note { pitch: 62, start: 1.0, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
        Note { pitch: 65, start: 2.0, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
        Note { pitch: 69, start: 3.0, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
        Note { pitch: 72, start: 3.5, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN },
    ];
    playing(notes, 1)
}

fn playing(notes: Vec<Note>, midi_rows: usize) -> Project {
    let mut patch = Params::DEFAULT;
    patch.amp.attack_ms = 1.0;
    patch.amp.sustain = 1.0;
    patch.amp.release_ms = 1.0;
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = iter::repeat_n(midi(Arp::DEFAULT), midi_rows).chain([Row::Core(core_layer(1.0, patch))]).collect();
    project.tracks[0].clips.push(Clip { start: 0, length: ticks(LOOP_BEATS), label: String::new(), notes, file: None });
    project
}

fn note(pitch: u8, start: f32, length: f32, join: Join) -> Note {
    Note { pitch, start, length, velocity: VELOCITY, articulation: Articulation { join, ..Articulation::PLAIN } }
}

fn sent(notes: Vec<Note>, midi_rows: usize) -> Vec<(u8, i64, i64)> {
    let frame = |beat: f64| (beat * FRAMES_PER_BEAT).round() as i64;
    let mut sent: Vec<(u8, i64, i64)> = sent_notes(&playing(notes, midi_rows), 0, midi_rows - 1).iter().map(|note| (note.pitch, frame(note.start), frame(note.end))).collect();
    sent.sort_unstable_by_key(|&(pitch, start, _)| (start, pitch));
    sent
}

fn peaks_around_stop(project: &Project, blocks: usize, seek: Option<f64>) -> (f32, f32) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    audio.sync(project, None, &[], &[]);
    audio.set_loop(Some((0.0, LOOP_BEATS)));
    audio.play(0.0);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..blocks {
        renderer.render(&mut l, &mut r);
    }
    if let Some(beat) = seek {
        audio.play(beat);
        for _ in 0..BLOCKS_AFTER_SEEK {
            renderer.render(&mut l, &mut r);
        }
    }
    let heard = peak_of(&l);
    audio.stop();
    let settle = (SAMPLE_RATE * SETTLE_SECONDS) as usize / BLOCK;
    let listen = (SAMPLE_RATE * LISTEN_SECONDS) as usize / BLOCK;
    let mut peak = 0.0f32;
    for block in 0..settle + listen {
        renderer.render(&mut l, &mut r);
        if block >= settle {
            peak = l.iter().fold(peak, |peak, sample| peak.max(sample.abs()));
        }
    }
    (heard, peak)
}

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(jobs.len());
    let mut done: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    iter::from_fn(|| {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        jobs.get(at).map(|job| (at, work(job)))
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_else(|panic| panic::resume_unwind(panic))).collect()
    });
    done.sort_unstable_by_key(|&(at, _)| at);
    done.into_iter().map(|(_, result)| result).collect()
}

fn loud_after(seek: Option<f64>) -> Vec<String> {
    let project = project();
    let stops: Vec<usize> = (1..LAST_OFFSET).step_by(OFFSET_STRIDE).collect();
    let peaks = side_by_side(&stops, |&blocks| peaks_around_stop(&project, blocks, seek));
    stops
        .into_iter()
        .zip(peaks)
        .filter_map(|(blocks, (heard, peak))| {
            if heard < AUDIBLE {
                Some(format!("stopped after {blocks} blocks: peak {heard} in the last block before the stop, nothing sounding to cut"))
            } else {
                (peak >= SILENT).then(|| format!("stopped after {blocks} blocks: peak {peak} half a second on"))
            }
        })
        .collect()
}

#[test]
fn stopping_anywhere_leaves_nothing_sounding() {
    let loud = loud_after(None);
    assert!(loud.is_empty(), "{loud:#?}");
}

#[test]
fn seeking_then_stopping_leaves_nothing_sounding() {
    let loud = loud_after(Some(SEEK_TO));
    assert!(loud.is_empty(), "{loud:#?}");
}

#[test]
fn a_tied_or_sliding_note_one_frame_long_ends_a_frame_after_it_starts() {
    let beat = beat_frame(1) as i64;
    for join in JOINS {
        for (from, to) in [(62, 71), (71, 62), (62, 62)] {
            for midi_rows in [1, 2] {
                let got = sent(vec![note(from, 0.0, 1.0, Join::Play), note(to, 1.0, ONE_FRAME, join)], midi_rows);
                assert_eq!(got, [(from, 0, beat), (to, beat, beat + 1)], "wanted pitch {from} handed over to a one frame {join:?} on pitch {to} through {midi_rows} MIDI rows, as pitch, first frame and last");
            }
        }
        let alone = sent(vec![note(62, 1.0, ONE_FRAME, join)], 1);
        assert_eq!(alone, [(62, beat, beat + 1)], "wanted a one frame {join:?} with nothing before it to end a frame after it starts");
        let chord = sent(vec![note(62, 1.0, ONE_FRAME, join), note(65, 1.0, ONE_FRAME, join)], 1);
        assert_eq!(chord, [(62, beat, beat + 1), (65, beat, beat + 1)], "wanted two one frame notes starting together as {join:?} to both end a frame later");
    }
}

#[test]
fn a_note_shorter_than_a_frame_never_hangs() {
    for join in [Join::Play, Join::Tie, Join::Slide] {
        for midi_rows in [1, 2] {
            for before in [None, Some(note(60, 0.0, 1.0, Join::Play)), Some(note(64, 0.0, 1.0, Join::Play))] {
                let notes: Vec<Note> = before.into_iter().chain([note(62, 1.0, UNDER_A_FRAME, join)]).collect();
                let heard = song_render(&playing(notes, midi_rows), beat_frame(3));
                let peak = peak_of(&heard[0][beat_frame(2)..]);
                assert!(peak < SILENT, "wanted a {join:?} note shorter than a frame, after {before:?} and through {midi_rows} MIDI rows, silent a beat after it, got a peak of {peak}");
            }
        }
    }
}

#[test]
fn a_note_starting_on_the_frame_a_shorter_one_on_its_pitch_starts_and_ends_plays_its_whole_length() {
    for midi_rows in [1, 2] {
        let got = sent(vec![note(62, 1.0, UNDER_A_FRAME, Join::Play), note(62, 1.0 + UNDER_A_FRAME, 1.0, Join::Play)], midi_rows);
        assert_eq!(got, [(62, beat_frame(1) as i64, beat_frame(2) as i64)], "wanted the longer note kept to its own end through {midi_rows} MIDI rows");
    }
}

#[test]
fn a_tie_takes_over_the_one_note_ending_nearest_it_and_the_others_keep_their_own_ends() {
    let beat = beat_frame(1) as i64;
    for join in JOINS {
        let got = sent(vec![note(60, 0.0, 1.0 + ONE_FRAME, Join::Play), note(64, 0.0, 1.0, Join::Play), note(69, 0.0, 1.0 + ONE_FRAME, Join::Play), note(67, 1.0, 1.0, join)], 1);
        assert_eq!(got, [(60, 0, beat + 1), (64, 0, beat), (69, 0, beat + 1), (67, beat, 2 * beat)], "wanted only the note ending where the {join:?} starts to hand over to it");
    }
}

#[test]
fn notes_ending_a_little_off_the_ties_they_lead_into_still_hand_over_to_them() {
    let beat = beat_frame(1) as i64;
    for join in JOINS {
        for length in [1.0 - SLOPPY, 1.0 + SLOPPY] {
            let got = sent(vec![note(64, 0.0, length, Join::Play), note(67, 1.0, 1.0, join)], 1);
            assert_eq!(got, [(64, 0, beat), (67, beat, 2 * beat)], "wanted a note {length} beats long to end where the {join:?} on beat 1 starts");
        }
        let chord = sent(vec![note(60, 0.0, 1.0 - SLOPPY, Join::Play), note(64, 0.0, 1.0 - HAIR, Join::Play), note(67, 0.0, 1.0 + SLOPPY, Join::Play), note(62, 1.0, 1.0, join), note(65, 1.0, 1.0, join), note(69, 1.0, 1.0, join)], 1);
        assert_eq!(chord, [(60, 0, beat), (64, 0, beat), (67, 0, beat), (62, beat, 2 * beat), (65, beat, 2 * beat), (69, beat, 2 * beat)], "wanted each note of a chord handed over to its own {join:?}");
    }
}
