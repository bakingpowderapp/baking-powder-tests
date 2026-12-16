use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::fx::Kind;
use bp::project::{Clip, Note, Project, TICKS_PER_BEAT, Track, VELOCITY};
use support::{AUDIBLE, BLOCK, FRAMES_PER_BEAT, LEVEL, SAMPLE_RATE, beat_frame, channels_apart, core, effect, midi, peak_of};

const NAMES: [&str; 4] = ["A", "B", "C", "D"];
const PITCHES: [Option<u8>; 4] = [Some(57), None, Some(64), Some(71)];
const GAINS: [f32; 4] = [0.9, 0.8, 0.6, 0.4];
const DELETED: usize = 1;
const NOTE_BEATS: f32 = 6.0;
const CLIP_BEATS: i32 = 8;
const DELETED_AT: usize = 1;
const UNDONE_AT: usize = 2;
const HEARD_UNTIL: usize = 4;

fn song() -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    for (at, ((name, pitch), gain)) in NAMES.iter().zip(PITCHES).zip(GAINS).enumerate() {
        let notes = pitch.map(|pitch| Note { pitch, start: 0.0, length: NOTE_BEATS, velocity: VELOCITY, articulation: Articulation::PLAIN });
        let clips = notes.map(|note| Clip { start: 0, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None }).into_iter().collect();
        project.add_track_outside(at, Track { name: String::from(*name), rack: vec![midi(Arp::DEFAULT), core(LEVEL), effect(Kind::Delay)], clips, gain, ..Track::blank() });
    }
    project.seed();
    project
}

fn render_to(renderer: &mut Renderer, heard: &mut [Vec<f32>; 2], frame: usize) {
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    while heard[0].len() < frame {
        let n = BLOCK.min(frame - heard[0].len());
        renderer.render(&mut l[..n], &mut r[..n]);
        heard[0].extend_from_slice(&l[..n]);
        heard[1].extend_from_slice(&r[..n]);
    }
}

fn played(delete_and_undo: bool) -> [Vec<f32>; 2] {
    let song = song();
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    audio.sync(&song, None, &[], &[]);
    audio.play(0.0);
    let mut heard = [Vec::new(), Vec::new()];
    render_to(&mut renderer, &mut heard, beat_frame(DELETED_AT));
    if delete_and_undo {
        let mut deleted = song.clone();
        assert!(deleted.remove_track(DELETED), "wanted B deleted from the song");
        audio.remove(DELETED);
        audio.sync(&deleted, None, &[], &[]);
    }
    render_to(&mut renderer, &mut heard, beat_frame(UNDONE_AT));
    if delete_and_undo {
        audio.sync(&song, None, &[], &[]);
    }
    render_to(&mut renderer, &mut heard, beat_frame(HEARD_UNTIL));
    heard
}

fn beat_of(frame: Option<usize>) -> Option<f64> {
    frame.map(|frame| frame as f64 / FRAMES_PER_BEAT)
}

#[test]
fn deleting_a_silent_track_while_playing_and_undoing_it_leaves_every_other_track_playing_its_own_voices_and_tails() {
    let untouched = played(false);
    let after_undo = peak_of(&untouched[0][beat_frame(UNDONE_AT)..]);
    assert!(after_undo > AUDIBLE, "wanted A, C and D sounding their notes and echoes after beat {UNDONE_AT}, got a peak of {after_undo}");
    let edited = played(true);
    let [left, right] = channels_apart(&edited, &untouched);
    assert!(left.is_none() && right.is_none(), "wanted A, C and D to play on through B's delete at beat {DELETED_AT} and its undo at beat {UNDONE_AT} as they play when nothing happens, but the output first differs at beat {:?} on the left and {:?} on the right", beat_of(left), beat_of(right));
}
