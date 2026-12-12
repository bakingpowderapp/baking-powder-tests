use bp::arp::{Arp, Articulation};
use bp::audio::Audio;
use bp::core::Params;
use bp::fx::{self, Kind, Slot};
use bp::project::{Clip, Note, Project, Row, VELOCITY};
use support::{BLOCK, LEVEL, NO_END, Onsets, SAMPLE_RATE, WITHIN, beat_frame, core_layer, midi};

const NOTE_BEAT: usize = 1;
const FRAMES: usize = 25_600;
const LIMITER: usize = 71;
const EXACT: f32 = 1e-6;
const C4: u8 = 60;

fn limiter() -> Row {
    let mut slot = Slot::new(Kind::Utility);
    if let fx::Params::Utility(p) = &mut slot.params {
        p.limit = true;
        p.hard = false;
        p.ceiling_db = 0.0;
        p.lookahead_ms = 1.5;
    }
    Row::Effect(slot)
}

fn snappy() -> Params {
    let mut patch = Params::DEFAULT;
    patch.amp.attack_ms = 1.0;
    patch.amp.release_ms = 1.0;
    patch
}

fn noted(master: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, snappy()))];
    project.tracks[0].clips.push(Clip::midi(0, String::from("note"), vec![Note { pitch: C4, start: NOTE_BEAT as f32, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN }], NO_END));
    project.master.rack = master;
    project.metronome = true;
    project
}

fn notes_only(project: &Project) -> Project {
    let mut quiet = project.clone();
    quiet.metronome = false;
    quiet
}

fn click_only(project: &Project) -> Project {
    let mut bare = project.clone();
    for track in &mut bare.tracks {
        track.clips.clear();
    }
    bare
}

fn render(project: &Project) -> (Vec<f32>, usize) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    audio.sync(project, None, &[], &[]);
    let output = audio.timing().output;
    audio.play(0.0);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut out = Vec::with_capacity(FRAMES + BLOCK);
    while out.len() < FRAMES {
        renderer.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out.truncate(FRAMES);
    (out, output)
}

fn onsets(out: &[f32]) -> Vec<usize> {
    let mut onsets = Onsets::default();
    onsets.feed(out);
    onsets.at
}

fn on_grid(at: &[usize], wanted: &[usize]) -> bool {
    at.len() == wanted.len() && at.iter().zip(wanted).all(|(got, want)| got.abs_diff(*want) <= WITHIN)
}

#[test]
fn a_limiter_on_the_master_shifts_the_note_and_the_click_together() {
    let (limited, plain) = (noted(vec![limiter()]), noted(Vec::new()));
    let ((with, output), (without, _)) = (render(&limited), render(&plain));
    assert_eq!(output, LIMITER, "wanted the output latency at {LIMITER}, got {output}");
    let apart = without.iter().zip(&with[LIMITER..]).position(|(plain, late)| (plain - late).abs() > EXACT);
    assert_eq!(apart, None, "wanted the whole output shifted by {LIMITER}, got a first difference at frame {apart:?} of the plain output");
    let note = [beat_frame(NOTE_BEAT) + LIMITER];
    let at = onsets(&render(&notes_only(&limited)).0);
    assert!(on_grid(&at, &note), "wanted the note's onset at frame {note:?}, got {at:?}");
    let beats: Vec<usize> = (0..=NOTE_BEAT).map(|beat| beat_frame(beat) + LIMITER).collect();
    let at = onsets(&render(&click_only(&limited)).0);
    assert!(on_grid(&at, &beats), "wanted the metronome at frames {beats:?}, got {at:?}");
}
