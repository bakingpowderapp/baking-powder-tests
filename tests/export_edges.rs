use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer, Tail};
use bp::core::Params;
use bp::fx::params::{Freak, FreakSlope};
use bp::fx::{self, Kind, Slot};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Timing, Track, VELOCITY};
use bp::wav::{Depth, Wav, Wave};
use std::f64::consts::TAU;
use std::sync::Arc;
use support::{AUDIBLE, BLOCK, SILENT, core_layer, midi, pcm16};

const RATE: f64 = 48_000.0;
const SECONDS_PER_MINUTE: f64 = 60.0;
const TEMPOS: [f64; 4] = [120.0, 128.0, 174.0, 137.3];
const BEAT: i32 = TICKS_PER_BEAT;
const FROM_ZERO: (i32, i32) = (0, 4 * BEAT);
const OFF_BEAT: (i32, i32) = (4 * BEAT + BEAT / 2, 8 * BEAT + BEAT / 4);
const THIRDS: (i32, i32) = (3 * BEAT + BEAT / 3, 7 * BEAT + 2 * BEAT / 5);
const QUARTERS: (i32, i32) = (6 * BEAT + BEAT / 4, 10 * BEAT + BEAT / 5);
const SPANS: [(i32, i32); 4] = [FROM_ZERO, OFF_BEAT, THIRDS, QUARTERS];
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SCALE: f32 = 8_388_608.0;
const EDGE: usize = 64;
const HELD: &str = "held";
const TONE: &str = "tone";
const WAVE_RATE: f64 = 44_100.0;
const WAVE_SECONDS: f64 = 8.0;
const TONE_HZ: f64 = 441.0;
const QUARTER: i16 = 8_192;
const LEVEL: f32 = 0.25;
const NEAR: f32 = 1e-5;
const KEY: u8 = 60;
const CORE_LEVEL: f64 = 0.25;
const RELEASE_MS: f64 = 200.0;
const SHOWN: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Sound {
    Held,
    Tone,
    Note,
    Ending,
    Starting,
}

const SOUNDING: [Sound; 3] = [Sound::Held, Sound::Tone, Sound::Note];
const EVERY_SOUND: [Sound; 5] = [Sound::Held, Sound::Tone, Sound::Note, Sound::Ending, Sound::Starting];

impl Sound {
    fn named(self) -> &'static str {
        match self {
            Sound::Held => "a held clip across the cut",
            Sound::Tone => "a tone across the cut",
            Sound::Note => "a sustained Core note across the cut",
            Sound::Ending => "a tone ending on the cut",
            Sound::Starting => "a held clip starting on the cut",
        }
    }

    fn track(self, (_, end): (i32, i32)) -> Track {
        let audio = |start: i32, length: i32, name: &str| Track { clips: vec![Clip::audio(start, length, String::from(name), String::from(name))], ..Track::audio() };
        match self {
            Sound::Held => audio(end - BEAT, 2 * BEAT, HELD),
            Sound::Tone => audio(end - 3 * BEAT / 2, 2 * BEAT, TONE),
            Sound::Ending => audio(end - BEAT, BEAT, TONE),
            Sound::Starting => audio(end, BEAT, HELD),
            Sound::Note => {
                let note = Note { pitch: KEY, start: 0.0, length: 2.0, velocity: VELOCITY, articulation: Articulation::PLAIN };
                let clip = Clip { start: end - BEAT, length: 2 * BEAT, label: String::new(), notes: vec![note], file: None };
                Track { rack: vec![midi(Arp::DEFAULT), sustained()], clips: vec![clip], ..Track::blank() }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Blocks {
    Even,
    Ragged,
}

impl Blocks {
    fn sizes(self) -> Box<dyn Iterator<Item = usize>> {
        match self {
            Blocks::Even => Box::new(std::iter::repeat(BLOCK)),
            Blocks::Ragged => Box::new(RAGGED.iter().copied().cycle()),
        }
    }
}

struct Player {
    renderer: Renderer,
    audio: Audio,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Player {
    fn new(project: &Project, from: f64, range: Option<(f64, f64)>) -> Player {
        let (mut audio, mut renderer) = Audio::open(RATE, MAX_FRAMES, support::inline());
        renderer.patient();
        audio.sync(project, None, &[], &waves());
        audio.set_loop(range);
        audio.play(from);
        Player { renderer, audio, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES] }
    }

    fn written(&mut self, frames: usize, blocks: Blocks) -> Vec<[u8; BYTES_PER_FRAME]> {
        let mut file = Wav::new(frames);
        let (mut done, mut sizes) = (0, blocks.sizes());
        while done < frames {
            let n = sizes.next().unwrap_or(BLOCK).min(frames - done);
            self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
            file.append(&self.left[..n], &self.right[..n]);
            done += n;
        }
        frames_of(&file.finish()).to_vec()
    }
}

fn frames_per_beat(bpm: f64) -> f64 {
    RATE * SECONDS_PER_MINUTE / bpm
}

fn frame(bpm: f64, beat: f64) -> usize {
    (beat * frames_per_beat(bpm) + 0.5).floor() as usize
}

fn beats(ticks: i32) -> f64 {
    f64::from(ticks) / f64::from(TICKS_PER_BEAT)
}

fn span_frames(bpm: f64, (start, end): (i32, i32)) -> usize {
    frame(bpm, beats(end)) - frame(bpm, beats(start))
}

fn held_wave() -> Arc<Wave> {
    Arc::new(Wave::sound(String::from(HELD), WAVE_RATE, 1, Depth::Pcm16, pcm16(vec![QUARTER; (WAVE_SECONDS * WAVE_RATE) as usize])))
}

fn tone_wave() -> Arc<Wave> {
    let pcm = (0..(WAVE_SECONDS * WAVE_RATE) as usize).map(|frame| (f64::from(QUARTER) * (TAU * TONE_HZ * frame as f64 / WAVE_RATE).cos()).round() as i16).collect();
    Arc::new(Wave::sound(String::from(TONE), WAVE_RATE, 1, Depth::Pcm16, pcm16(pcm)))
}

fn waves() -> [Arc<Wave>; 2] {
    [held_wave(), tone_wave()]
}

fn sustained() -> Row {
    let mut patch = Params::DEFAULT;
    patch.amp.sustain = 1.0;
    patch.amp.release_ms = RELEASE_MS;
    Row::Core(core_layer(CORE_LEVEL, patch))
}

fn linear_crossover() -> Row {
    Row::Effect(Slot { params: fx::Params::Freak(Freak { slope: FreakSlope::Linear, oversample: false, ..Freak::DEFAULT }), ..Slot::new(Kind::Freak) })
}

fn song(bpm: f64, tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.bpm = bpm;
    project.metronome = false;
    project.tracks = tracks;
    project
}

fn sounding(bpm: f64, span: (i32, i32), sounds: &[Sound]) -> Project {
    song(bpm, sounds.iter().map(|sound| sound.track(span)).collect())
}

fn frames_of(bytes: &[u8]) -> &[[u8; BYTES_PER_FRAME]] {
    bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0
}

fn sample(frame: &[u8; BYTES_PER_FRAME]) -> f32 {
    (i32::from_le_bytes([0, frame[0], frame[1], frame[2]]) >> 8) as f32 / SCALE
}

fn exported(project: &Project, span: (i32, i32), tail: Tail) -> Vec<[u8; BYTES_PER_FRAME]> {
    frames_of(&support::bounce(project, &waves(), span, tail).expect("wanted the span to export")).to_vec()
}

fn named(bpm: f64, (start, end): (i32, i32)) -> String {
    format!("beats {} to {} at {bpm} bpm and {RATE} Hz", beats(start), beats(end))
}

fn parted(file: &[[u8; BYTES_PER_FRAME]], live: &[[u8; BYTES_PER_FRAME]]) -> Vec<(usize, f32, f32)> {
    file.iter().zip(live).enumerate().filter(|(_, (a, b))| a != b).map(|(at, (a, b))| (at, sample(a), sample(b))).collect()
}

fn ends_as_live(project: &Project, bpm: f64, span: (i32, i32), blocks: Blocks, what: &str) -> Vec<[u8; BYTES_PER_FRAME]> {
    let song = span_frames(bpm, span);
    let file = exported(project, span, Tail::Cut);
    assert_eq!(file.len(), song, "wanted the cut export of {} with {what} exactly {song} frames long, as far as the beat grid puts its end past its start, got {}", named(bpm, span), file.len());
    let output = Timing::of(project, RATE).output;
    let live = Player::new(project, beats(span.0), None).written(output + song, blocks);
    let apart = parted(&file, &live[output..]);
    let last: Vec<(usize, f32, f32)> = apart.iter().copied().filter(|&(at, _, _)| at + EDGE >= song).collect();
    assert!(
        apart.is_empty(),
        "wanted the cut export of {} with {what} to match live playback from beat {} written the same way, {output} frames of output latency on, sample for sample to its last frame; {} of {song} frames apart, {} of them in the last {EDGE}, the first as (frame, exported, live) {:?}, the last {:?}",
        named(bpm, span),
        beats(span.0),
        apart.len(),
        last.len(),
        &apart[..apart.len().min(SHOWN)],
        &last[last.len().saturating_sub(SHOWN)..]
    );
    file
}

fn every_span(sounds: &[Sound], blocks: Blocks, loud_at_the_end: bool) {
    for bpm in TEMPOS {
        for span in SPANS {
            let what = sounds.iter().map(|sound| sound.named()).collect::<Vec<_>>().join(", ");
            let file = ends_as_live(&sounding(bpm, span, sounds), bpm, span, blocks, &what);
            let last = file.last().map_or(0.0, sample).abs();
            assert!(!loud_at_the_end || last > AUDIBLE, "wanted {what} still sounding on the last frame of the cut export of {}, got {last}", named(bpm, span));
        }
    }
}

#[test]
fn a_cut_export_ends_on_a_held_clip_as_live_playback_does() {
    every_span(&[Sound::Held], Blocks::Even, true);
}

#[test]
fn a_cut_export_ends_on_a_tone_as_live_playback_does() {
    every_span(&[Sound::Tone], Blocks::Even, false);
}

#[test]
fn a_cut_export_ends_on_a_sustained_core_note_as_live_playback_does() {
    every_span(&[Sound::Note], Blocks::Even, true);
}

#[test]
fn a_cut_export_ends_on_a_clip_ending_with_it_as_live_playback_does() {
    every_span(&[Sound::Ending], Blocks::Even, false);
}

#[test]
fn a_cut_export_ends_on_every_sound_together_as_live_playback_in_ragged_blocks_does() {
    every_span(&EVERY_SOUND, Blocks::Ragged, true);
}

#[test]
fn a_cut_export_keeps_a_held_clip_at_full_level_through_its_last_64_frames() {
    for bpm in TEMPOS {
        for span in SPANS {
            let file = exported(&sounding(bpm, span, &[Sound::Held]), span, Tail::Cut);
            let low: Vec<(usize, f32)> = file.iter().enumerate().skip(file.len() - EDGE).map(|(at, frame)| (at, sample(frame))).filter(|&(_, level)| (level - LEVEL).abs() > NEAR).collect();
            assert!(low.is_empty(), "wanted a held clip across the cut of {} within {NEAR} of {LEVEL} on each of the export's last {EDGE} frames, as live playback holds it, got (frame, level) {:?}", named(bpm, span), &low[..low.len().min(SHOWN)]);
        }
    }
}

#[test]
fn a_cut_export_is_as_long_as_the_beat_grid_puts_its_end_past_its_start() {
    for bpm in TEMPOS {
        for span in SPANS {
            let file = exported(&sounding(bpm, span, &[Sound::Held]), span, Tail::Cut);
            let wanted = span_frames(bpm, span);
            assert_eq!(file.len(), wanted, "wanted the cut export of {} as long as round(end × {RATE} × 60 / {bpm}) less round(start × {RATE} × 60 / {bpm}), {wanted} frames, got {}", named(bpm, span), file.len());
        }
    }
}

#[test]
fn a_cut_export_is_as_long_as_a_live_pass_of_a_loop_over_its_span() {
    for bpm in TEMPOS {
        for span in SPANS {
            let project = sounding(bpm, span, &[Sound::Starting]);
            let file = exported(&project, span, Tail::Cut);
            let mut player = Player::new(&project, beats(span.0), Some((beats(span.0), beats(span.1))));
            player.written(file.len() - 1, Blocks::Ragged);
            let early = player.audio.position().wraps;
            player.written(1, Blocks::Even);
            let wrapped = player.audio.position().wraps;
            assert_eq!((early, wrapped), (0, 1), "wanted a live loop over {} played from its start to wrap on frame {}, the length of its cut export, not before; wrapped {early} times by the frame before, {wrapped} by then", named(bpm, span), file.len());
        }
    }
}

#[test]
fn a_cut_export_of_a_loop_region_matches_the_first_live_pass_to_its_last_frame() {
    for bpm in TEMPOS {
        for span in SPANS {
            let project = sounding(bpm, span, &EVERY_SOUND);
            let file = exported(&project, span, Tail::Cut);
            let live = Player::new(&project, beats(span.0), Some((beats(span.0), beats(span.1)))).written(file.len(), Blocks::Ragged);
            let apart = parted(&file, &live);
            assert!(apart.is_empty(), "wanted the cut export of {} with {} to match the first pass of a live loop over it, sample for sample to the frame before the wrap; {} frames apart, the last as (frame, exported, live) {:?}", named(bpm, span), EVERY_SOUND.map(Sound::named).join(", "), apart.len(), &apart[apart.len().saturating_sub(SHOWN)..]);
        }
    }
}

#[test]
fn a_cut_export_never_hears_a_clip_starting_on_its_end() {
    for bpm in TEMPOS {
        for span in SPANS {
            let with = exported(&sounding(bpm, span, &[Sound::Ending, Sound::Starting]), span, Tail::Cut);
            let without = exported(&sounding(bpm, span, &[Sound::Ending]), span, Tail::Cut);
            let apart = parted(&with, &without);
            assert!(with.len() == without.len() && apart.is_empty(), "wanted the cut export of {} the same with a held clip starting on its end as without it; {} frames against {}, apart at (frame, with, without) {:?}", named(bpm, span), with.len(), without.len(), &apart[..apart.len().min(SHOWN)]);
        }
    }
}

#[test]
fn a_cut_export_through_a_latent_rack_ends_as_live_playback_does() {
    for bpm in TEMPOS {
        for span in SPANS {
            let mut tracks: Vec<Track> = SOUNDING.iter().map(|sound| sound.track(span)).collect();
            tracks[0].rack.push(linear_crossover());
            let project = song(bpm, tracks);
            let output = Timing::of(&project, RATE).output;
            assert!(output > 0, "wanted a linear-phase Freak to give the song output latency");
            let file = ends_as_live(&project, bpm, span, Blocks::Ragged, &format!("{} through a linear-phase Freak on the held clip", SOUNDING.map(Sound::named).join(", ")));
            let last = file.last().map_or(0.0, sample).abs();
            assert!(last > AUDIBLE, "wanted the latent song still sounding on the last frame of its cut export of {}, got {last}", named(bpm, span));
        }
    }
}

#[test]
fn a_rings_export_holds_its_span_as_live_playback_does_then_rings_on() {
    for bpm in TEMPOS {
        for span in SPANS {
            let project = sounding(bpm, span, &[Sound::Note]);
            let song = span_frames(bpm, span);
            let file = exported(&project, span, Tail::Rings);
            assert!(file.len() > song, "wanted the ringing export of {} longer than its {song} frame span, got {}", named(bpm, span), file.len());
            let live = Player::new(&project, beats(span.0), None).written(song, Blocks::Even);
            let apart = parted(&file[..song], &live);
            assert!(apart.is_empty(), "wanted the ringing export of {} with a sustained Core note across its end to match live playback through its span, sample for sample; {} frames apart, the last as (frame, exported, live) {:?}", named(bpm, span), apart.len(), &apart[apart.len().saturating_sub(SHOWN)..]);
            let rings = file[song..].iter().take(EDGE).any(|frame| sample(frame).abs() > SILENT);
            assert!(rings, "wanted the note's release ringing on past the end of the ringing export of {}", named(bpm, span));
        }
    }
}
