use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::division::Division;
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use bp::wav::{Depth, Wave};
use std::f64::consts::TAU;
use std::sync::Arc;
use support::{AUDIBLE, BLOCK, Onsets, SILENT, WITHIN, core_layer, midi, pcm16};

const SECONDS_PER_MINUTE: f64 = 60.0;
const DEFAULT_120: Pace = Pace { bpm: 120.0, rate: 48_000.0 };
const CD_128: Pace = Pace { bpm: 128.0, rate: 44_100.0 };
const STUDIO_174: Pace = Pace { bpm: 174.0, rate: 48_000.0 };
const HIGH_137: Pace = Pace { bpm: 137.3, rate: 96_000.0 };
const EVERY_PACE: [Pace; 4] = [DEFAULT_120, CD_128, STUDIO_174, HIGH_137];
const FRACTIONAL: [Pace; 3] = [CD_128, STUDIO_174, HIGH_137];
const BEAT: i32 = TICKS_PER_BEAT;
const LOOP: (i32, i32) = (4 * BEAT, 8 * BEAT);
const OFF_BEAT_LOOP: (i32, i32) = (4 * BEAT + BEAT / 2, 8 * BEAT + BEAT / 4);
const THIRDS_LOOP: (i32, i32) = (3 * BEAT + BEAT / 3, 7 * BEAT + 2 * BEAT / 5);
const LOOPS: [(i32, i32); 3] = [LOOP, OFF_BEAT_LOOP, THIRDS_LOOP];
const LEAD_IN: f64 = 1.3;
const INTO: f64 = 1.3;
const WRAPS: usize = 6;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const HELD: &str = "held";
const TONE: &str = "tone";
const WAVE_RATE: f64 = 44_100.0;
const WAVE_SECONDS: f64 = 4.0;
const TONE_HZ: f64 = 441.0;
const QUARTER: i16 = 8_192;
const TONES: [(i32, i32, &str); 3] = [(0, BEAT, TONE), (3 * BEAT / 2, BEAT, TONE), (27 * BEAT / 10, 3 * BEAT / 5, HELD)];
const NOTES: [f32; 3] = [0.25, 1.75, 3.0];
const NOTE_BEATS: f32 = 0.25;
const KEY: u8 = 60;
const ENVELOPE_MS: f64 = 1.0;
const CORE_LEVEL: f64 = 0.25;
const SHOWN: usize = 4;

#[derive(Clone, Copy)]
struct Pace {
    bpm: f64,
    rate: f64,
}

impl Pace {
    fn frames_per_beat(self) -> f64 {
        self.rate * SECONDS_PER_MINUTE / self.bpm
    }

    fn frame(self, beat: f64) -> i64 {
        (beat * self.frames_per_beat() + 0.5).floor() as i64
    }

    fn named(self) -> String {
        format!("{} bpm at {} Hz", self.bpm, self.rate)
    }
}

#[derive(Clone, Copy)]
enum Entry {
    Zero,
    Before,
    Start,
    Inside,
}

impl Entry {
    const EVERY: [Entry; 4] = [Entry::Zero, Entry::Before, Entry::Start, Entry::Inside];
    const OUTSIDE_THE_START: [Entry; 3] = [Entry::Zero, Entry::Before, Entry::Inside];

    fn beat(self, start: f64) -> f64 {
        match self {
            Entry::Zero => 0.0,
            Entry::Before => start - LEAD_IN,
            Entry::Start => start,
            Entry::Inside => start + INTO,
        }
    }
}

#[derive(Clone, Copy)]
enum Sound {
    Clips,
    Notes,
    Clicks,
    Arp,
}

const MIXED: [Sound; 3] = [Sound::Clips, Sound::Notes, Sound::Clicks];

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

    fn named(self) -> String {
        match self {
            Blocks::Even => format!("even blocks of {BLOCK}"),
            Blocks::Ragged => format!("ragged blocks of {RAGGED:?}"),
        }
    }
}

#[derive(Clone, Copy)]
struct Lap {
    pace: Pace,
    range: (i32, i32),
    from: f64,
    start: f64,
    end: f64,
}

impl Lap {
    fn of(pace: Pace, range: (i32, i32), entry: Entry) -> Lap {
        let (start, end) = (beats(range.0), beats(range.1));
        Lap { pace, range, from: entry.beat(start), start, end }
    }

    fn at(self, beat: f64) -> i64 {
        self.pace.frame(beat) - self.pace.frame(self.from)
    }

    fn pass(self) -> usize {
        (self.pace.frame(self.end) - self.pace.frame(self.start)) as usize
    }

    fn opening(self) -> i64 {
        self.at(self.start)
    }

    fn wraps(self, count: usize) -> Vec<usize> {
        let first = self.at(self.end) as usize;
        (0..count).map(|lap| first + lap * self.pass()).collect()
    }

    fn heard(self) -> usize {
        self.wraps(WRAPS + 1)[WRAPS] + self.pass() / 2
    }

    fn grid(self, offsets: &[f64]) -> Vec<usize> {
        let opening = offsets.iter().map(|&offset| self.start + offset).filter(|&beat| beat >= self.from).map(|beat| self.at(beat) as usize);
        let laps = self.wraps(WRAPS + 1).into_iter().flat_map(move |wrap| offsets.iter().map(move |&offset| wrap + (self.pace.frame(self.start + offset) - self.pace.frame(self.start)) as usize));
        opening.chain(laps).collect()
    }

    fn named(self) -> String {
        format!("a loop over beats {} to {} at {}, played from beat {}", self.start, self.end, self.pace.named(), self.from)
    }
}

struct Player {
    audio: Audio,
    renderer: Renderer,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Player {
    fn new(project: &Project, pace: Pace, range: Option<(f64, f64)>, from: f64, held: bool) -> Player {
        let (mut audio, mut renderer) = Audio::open(pace.rate, MAX_FRAMES, support::inline());
        renderer.patient();
        audio.sync(project, None, &[], &waves());
        audio.set_loop(range);
        if held {
            audio.note_on(0, KEY, VELOCITY);
        }
        audio.play(from);
        Player { audio, renderer, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES] }
    }

    fn looping(sounds: &[Sound], lap: Lap) -> Player {
        Player::new(&song(lap, sounds), lap.pace, Some((lap.start, lap.end)), lap.from, held(sounds))
    }

    fn straight(sounds: &[Sound], lap: Lap, from: f64) -> Player {
        Player::new(&song(lap, sounds), lap.pace, None, from, held(sounds))
    }

    fn heard(&mut self, frames: usize, blocks: Blocks) -> [Vec<f32>; 2] {
        let mut heard = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
        let mut sizes = blocks.sizes();
        while heard[0].len() < frames {
            let n = sizes.next().unwrap_or(BLOCK).min(frames - heard[0].len());
            self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
            heard[0].extend_from_slice(&self.left[..n]);
            heard[1].extend_from_slice(&self.right[..n]);
        }
        heard
    }

    fn wraps(&self) -> usize {
        usize::from(self.audio.position().wraps)
    }
}

fn beats(ticks: i32) -> f64 {
    f64::from(ticks) / f64::from(TICKS_PER_BEAT)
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

fn struck() -> Row {
    let mut patch = Params::DEFAULT;
    patch.amp.attack_ms = ENVELOPE_MS;
    patch.amp.release_ms = ENVELOPE_MS;
    Row::Core(core_layer(CORE_LEVEL, patch))
}

fn held(sounds: &[Sound]) -> bool {
    sounds.iter().any(|sound| matches!(sound, Sound::Arp))
}

fn track(lap: Lap, sound: Sound) -> Option<Track> {
    let (start, end) = lap.range;
    match sound {
        Sound::Clips => Some(Track { clips: TONES.iter().map(|&(at, length, name)| Clip::audio(start + at, length, String::from(name), String::from(name))).collect(), ..Track::audio() }),
        Sound::Notes => {
            let note = |at: f32| Note { pitch: KEY, start: at, length: NOTE_BEATS, velocity: VELOCITY, articulation: Articulation::PLAIN };
            let clip = Clip { start, length: end - start, label: String::new(), notes: NOTES.iter().copied().map(note).collect(), file: None };
            Some(Track { rack: vec![midi(Arp::DEFAULT), struck()], clips: vec![clip], ..Track::blank() })
        }
        Sound::Arp => Some(Track { rack: vec![midi(Arp { on: true, rate: Division::Eighth, gate: Arp::MIN_GATE, retrigger: false, ..Arp::DEFAULT }), struck()], ..Track::blank() }),
        Sound::Clicks => None,
    }
}

fn song(lap: Lap, sounds: &[Sound]) -> Project {
    let mut project = Project::new();
    project.bpm = lap.pace.bpm;
    project.metronome = sounds.iter().any(|sound| matches!(sound, Sound::Clicks));
    let mut ordered: Vec<Sound> = sounds.iter().copied().filter(|sound| matches!(sound, Sound::Arp)).collect();
    ordered.extend(sounds.iter().copied().filter(|sound| !matches!(sound, Sound::Arp)));
    project.tracks = ordered.into_iter().filter_map(|sound| track(lap, sound)).collect();
    project
}

fn sounds_named(sounds: &[Sound]) -> String {
    let names: Vec<&str> = sounds
        .iter()
        .map(|sound| match sound {
            Sound::Clips => "tone and held clips",
            Sound::Notes => "Core notes",
            Sound::Clicks => "the metronome",
            Sound::Arp => "a held eighth note arp",
        })
        .collect();
    names.join(", ")
}

fn differs(a: &[Vec<f32>; 2], at: usize, b: &[Vec<f32>; 2], from: usize) -> bool {
    (0..2).any(|channel| a[channel][at].to_bits() != b[channel][from].to_bits())
}

fn gap(a: &[Vec<f32>; 2], at: usize, b: &[Vec<f32>; 2], from: usize) -> f32 {
    (0..2).map(|channel| (a[channel][at] - b[channel][from]).abs()).fold(0.0, f32::max)
}

type Parted = (usize, usize, usize, f32, f32, f32);

fn compare(got: &[Vec<f32>; 2], at: usize, wanted: &[Vec<f32>; 2], from: usize, frames: std::ops::Range<usize>, pass: usize) -> Option<Parted> {
    let apart: Vec<usize> = frames.filter(|&frame| differs(got, at + frame, wanted, from + frame)).collect();
    let first = *apart.first()?;
    let worst = apart.iter().map(|&frame| gap(got, at + frame, wanted, from + frame)).fold(0.0, f32::max);
    Some((pass, first, apart.len(), worst, got[0][at + first], wanted[0][from + first]))
}

fn loud(heard: &[Vec<f32>; 2], frames: std::ops::Range<usize>) -> f32 {
    frames.map(|frame| heard[0][frame].abs().max(heard[1][frame].abs())).fold(0.0, f32::max)
}

fn every_pass_alike(heard: &[Vec<f32>; 2], lap: Lap, what: &str) {
    let (pass, opening, wraps) = (lap.pass(), lap.opening(), lap.wraps(WRAPS + 1));
    let skip = (-opening).max(0) as usize;
    let first = (opening + skip as i64) as usize;
    let quiet: Vec<usize> = wraps[..WRAPS].iter().enumerate().filter(|&(_, &wrap)| loud(heard, wrap..wrap + pass) <= AUDIBLE).map(|(index, _)| index + 2).collect();
    assert!(quiet.is_empty(), "wanted {what} in {} heard on every pass, passes {quiet:?} were quiet", lap.named());
    let parted: Vec<Parted> = wraps[..WRAPS].iter().enumerate().filter_map(|(index, &wrap)| compare(heard, wrap + skip, heard, first, 0..pass - skip, index + 2)).map(|(pass, frame, apart, worst, got, wanted)| (pass, frame + skip, apart, worst, got, wanted)).collect();
    assert!(
        parted.is_empty(),
        "wanted {what} in {} to sound on every pass as on the first, sample for sample from frame {skip} of each {pass} frame pass, its wraps at {:?}; {} of {WRAPS} later passes apart from the first, the first as (pass, frame in it, frames apart, worst gap, got, wanted) {:?}",
        lap.named(),
        &wraps[..SHOWN],
        parted.len(),
        &parted[..parted.len().min(SHOWN)]
    );
    let later: Vec<Parted> = wraps[1..WRAPS].iter().enumerate().filter_map(|(index, &wrap)| compare(heard, wrap, heard, wraps[0], 0..pass, index + 3)).collect();
    assert!(later.is_empty(), "wanted {what} in {} to sound on every pass after the first wrap as on the second, sample for sample; {} passes apart, the first as (pass, frame in it, frames apart, worst gap, got, wanted) {:?}", lap.named(), later.len(), &later[..later.len().min(SHOWN)]);
}

fn looped(sounds: &[Sound], lap: Lap, blocks: Blocks) -> [Vec<f32>; 2] {
    let mut player = Player::looping(sounds, lap);
    let heard = player.heard(lap.heard(), blocks);
    assert_eq!(player.wraps(), WRAPS + 1, "wanted {} to wrap {} times in {} frames, its wraps due at {:?}, it wrapped {} times", lap.named(), WRAPS + 1, lap.heard(), lap.wraps(WRAPS + 1), player.wraps());
    heard
}

fn passes_alike(sounds: &[Sound], paces: &[Pace], entries: &[Entry], blocks: Blocks) {
    for &pace in paces {
        for range in LOOPS {
            for &entry in entries {
                let lap = Lap::of(pace, range, entry);
                every_pass_alike(&looped(sounds, lap, blocks), lap, &format!("{} in {}", sounds_named(sounds), blocks.named()));
            }
        }
    }
}

fn onsets(heard: &[f32]) -> Vec<usize> {
    let mut onsets = Onsets::default();
    onsets.feed(heard);
    onsets.at
}

fn on_the_grid(sounds: &[Sound], offsets: &[f64]) {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let heard = onsets(&looped(sounds, lap, Blocks::Ragged)[0]);
                let wanted: Vec<usize> = lap.grid(offsets).into_iter().filter(|&frame| frame < lap.heard()).collect();
                let late = |index: usize, frame: usize| heard.get(index).is_none_or(|&at| at < frame || at > frame + WITHIN);
                let parted: Vec<(usize, usize, Option<usize>)> = wanted.iter().enumerate().filter(|&(index, &frame)| late(index, frame)).map(|(index, &frame)| (index, frame, heard.get(index).copied())).collect();
                assert!(
                    parted.is_empty() && heard.len() == wanted.len(),
                    "wanted {} in {} heard within {WITHIN} frame after the grid frame of its beat on every pass, round(beat × {} × 60 / {}) less that of beat {}; {} onsets against {} wanted, {} late or early, the first as (onset, wanted frame, heard frame) {:?}",
                    sounds_named(sounds),
                    lap.named(),
                    pace.rate,
                    pace.bpm,
                    lap.from,
                    heard.len(),
                    wanted.len(),
                    parted.len(),
                    &parted[..parted.len().min(SHOWN)]
                );
            }
        }
    }
}

#[test]
fn clips_sound_alike_on_every_pass_entered_from_beat_0() {
    passes_alike(&[Sound::Clips], &EVERY_PACE, &[Entry::Zero], Blocks::Even);
}

#[test]
fn clips_sound_alike_on_every_pass_entered_from_before_the_loop() {
    passes_alike(&[Sound::Clips], &EVERY_PACE, &[Entry::Before], Blocks::Even);
}

#[test]
fn clips_sound_alike_on_every_pass_entered_from_the_loop_start() {
    passes_alike(&[Sound::Clips], &EVERY_PACE, &[Entry::Start], Blocks::Even);
}

#[test]
fn clips_sound_alike_on_every_pass_entered_from_inside_the_loop() {
    passes_alike(&[Sound::Clips], &EVERY_PACE, &[Entry::Inside], Blocks::Even);
}

#[test]
fn clips_sound_alike_on_every_pass_in_ragged_blocks() {
    passes_alike(&[Sound::Clips], &FRACTIONAL, &Entry::EVERY, Blocks::Ragged);
}

#[test]
fn the_metronome_clicks_alike_on_every_pass_from_any_entry() {
    passes_alike(&[Sound::Clicks], &EVERY_PACE, &Entry::EVERY, Blocks::Even);
}

#[test]
fn the_metronome_clicks_alike_on_every_pass_in_ragged_blocks() {
    passes_alike(&[Sound::Clicks], &FRACTIONAL, &Entry::EVERY, Blocks::Ragged);
}

#[test]
fn core_notes_sound_alike_on_every_pass_from_any_entry() {
    passes_alike(&[Sound::Notes], &EVERY_PACE, &Entry::EVERY, Blocks::Even);
}

#[test]
fn core_notes_sound_alike_on_every_pass_in_ragged_blocks() {
    passes_alike(&[Sound::Notes], &FRACTIONAL, &Entry::EVERY, Blocks::Ragged);
}

#[test]
fn clips_notes_and_clicks_together_sound_alike_on_every_pass_from_any_entry() {
    passes_alike(&MIXED, &FRACTIONAL, &Entry::EVERY, Blocks::Ragged);
}

#[test]
fn ragged_blocks_sound_every_pass_as_even_blocks_do() {
    for pace in FRACTIONAL {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let (ragged, even) = (looped(&MIXED, lap, Blocks::Ragged), looped(&MIXED, lap, Blocks::Even));
                let parted = compare(&ragged, 0, &even, 0, 0..lap.heard(), 0);
                assert!(parted.is_none(), "wanted {} in {} in {} to sound as in {}, sample for sample through {} wraps; apart as (pass, first frame, frames apart, worst gap, got, wanted) {parted:?}", sounds_named(&MIXED), lap.named(), Blocks::Ragged.named(), Blocks::Even.named(), WRAPS + 1);
            }
        }
    }
}

#[test]
fn the_first_pass_sounds_as_the_song_never_looped() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let first = lap.wraps(1)[0];
                let looping = Player::looping(&MIXED, lap).heard(first, Blocks::Ragged);
                let straight = Player::straight(&MIXED, lap, lap.from).heard(first, Blocks::Ragged);
                let parted = compare(&looping, 0, &straight, 0, 0..first, 1);
                assert!(parted.is_none(), "wanted {} in {} to sound up to its first wrap at frame {first} as the song played from beat {} with no loop, sample for sample; apart as (pass, first frame, frames apart, worst gap, got, wanted) {parted:?}", sounds_named(&MIXED), lap.named(), lap.from);
            }
        }
    }
}

#[test]
fn every_pass_sounds_as_the_song_played_straight_from_the_loop_start() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let heard = looped(&MIXED, lap, Blocks::Ragged);
                let straight = Player::straight(&MIXED, lap, lap.start).heard(lap.pass(), Blocks::Even);
                let parted: Vec<Parted> = lap.wraps(WRAPS).iter().enumerate().filter_map(|(index, &wrap)| compare(&heard, wrap, &straight, 0, 0..lap.pass(), index + 2)).collect();
                assert!(parted.is_empty(), "wanted every pass after a wrap of {} to sound as {} played from beat {} with no loop, sample for sample; {} of {WRAPS} passes apart, the first as (pass, frame in it, frames apart, worst gap, got, wanted) {:?}", lap.named(), sounds_named(&MIXED), lap.start, parted.len(), &parted[..parted.len().min(SHOWN)]);
            }
        }
    }
}

#[test]
fn the_first_pass_from_inside_the_loop_sounds_as_the_rest_of_every_pass() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            let lap = Lap::of(pace, range, Entry::Inside);
            let heard = looped(&MIXED, lap, Blocks::Ragged);
            let into = (-lap.opening()) as usize;
            let rest = lap.pass() - into;
            let parted: Vec<Parted> = lap.wraps(WRAPS).iter().enumerate().filter_map(|(index, &wrap)| compare(&heard, wrap + into, &heard, 0, 0..rest, index + 2)).collect();
            assert!(parted.is_empty(), "wanted {} played from beat {} to sound up to its first wrap as the last {rest} frames of every later pass, sample for sample; {} of {WRAPS} passes apart, the first as (pass, frame in it, frames apart, worst gap, got, wanted) {:?}", lap.named(), lap.from, parted.len(), &parted[..parted.len().min(SHOWN)]);
        }
    }
}

#[test]
fn the_loop_wraps_on_the_grid_frames_of_its_end() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::OUTSIDE_THE_START {
                let lap = Lap::of(pace, range, entry);
                let heard = looped(&[Sound::Clips], lap, Blocks::Ragged);
                let late: Vec<(usize, f32, f32)> = lap.wraps(WRAPS + 1).into_iter().filter(|&wrap| heard[0][wrap - 1].abs() > SILENT || heard[0][wrap].abs() <= SILENT).map(|wrap| (wrap, heard[0][wrap - 1], heard[0][wrap])).collect();
                assert!(late.is_empty(), "wanted {} to wrap every {} frames from frame {}, round(end × {} × 60 / {}) less that of beat {}, the tone on its start first heard on each wrap's frame and silence the frame before; {} wraps not, the first as (wrap frame, the frame before, the wrap's frame) {:?}", lap.named(), lap.pass(), lap.wraps(1)[0], pace.rate, pace.bpm, lap.from, late.len(), &late[..late.len().min(SHOWN)]);
            }
        }
    }
}

#[test]
fn every_pass_of_a_loop_is_as_long_as_the_grid_puts_its_end_after_its_start() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let mut player = Player::looping(&[Sound::Clips], lap);
                let mut done = 0;
                for (index, &wrap) in lap.wraps(WRAPS).iter().enumerate() {
                    player.heard(wrap - 1 - done, Blocks::Ragged);
                    assert_eq!(player.wraps(), index, "wanted {} to wrap {index} times by frame {}, the frame before its wrap at frame {wrap}, every pass {} frames, it wrapped {} times", lap.named(), wrap - 1, lap.pass(), player.wraps());
                    player.heard(1, Blocks::Even);
                    assert_eq!(player.wraps(), index + 1, "wanted {} to wrap for the {} time on frame {wrap}, every pass {} frames, it had wrapped {} times", lap.named(), index + 1, lap.pass(), player.wraps());
                    done = wrap;
                }
            }
        }
    }
}

#[test]
fn clicks_strike_every_pass_on_the_grid_frames_of_their_beats() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let first = lap.start.ceil();
                let offsets: Vec<f64> = (0..).map(|beat| first + f64::from(beat) - lap.start).take_while(|&offset| lap.start + offset < lap.end).collect();
                let heard = onsets(&looped(&[Sound::Clicks], lap, Blocks::Ragged)[0]);
                let from = lap.from.ceil();
                let opening: Vec<f64> = (0..).map(|beat| from + f64::from(beat)).take_while(|&beat| beat < lap.start).map(|beat| beat - lap.start).collect();
                let wanted: Vec<usize> = opening.iter().map(|&offset| (lap.at(lap.start + offset) + 1) as usize).chain(lap.grid(&offsets).into_iter().map(|frame| frame + 1)).filter(|&frame| frame < lap.heard()).collect();
                let parted: Vec<(usize, usize, Option<usize>)> = wanted.iter().enumerate().filter(|&(index, &frame)| heard.get(index) != Some(&frame)).map(|(index, &frame)| (index, frame, heard.get(index).copied())).collect();
                assert!(parted.is_empty() && heard.len() == wanted.len(), "wanted the metronome in {} heard a frame after the grid frame of every beat, on every pass; {} clicks against {} wanted, {} apart, the first as (click, wanted frame, heard frame) {:?}", lap.named(), heard.len(), wanted.len(), parted.len(), &parted[..parted.len().min(SHOWN)]);
            }
        }
    }
}

#[test]
fn clips_start_every_pass_on_the_grid_frames_of_their_beats() {
    let offsets: Vec<f64> = TONES.iter().map(|&(at, _, _)| beats(at)).collect();
    on_the_grid(&[Sound::Clips], &offsets);
}

#[test]
fn notes_strike_every_pass_on_the_grid_frames_of_their_beats() {
    let offsets: Vec<f64> = NOTES.iter().map(|&at| f64::from(at)).collect();
    on_the_grid(&[Sound::Notes], &offsets);
}

#[test]
fn arp_steps_strike_alike_on_every_pass_from_any_entry() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            for entry in Entry::EVERY {
                let lap = Lap::of(pace, range, entry);
                let heard = looped(&[Sound::Arp], lap, Blocks::Ragged);
                let struck = onsets(&heard[0]);
                let wraps = lap.wraps(WRAPS + 1);
                let pass_of = |frame: usize| wraps.partition_point(|&wrap| wrap <= frame);
                let within = |pass: usize| -> Vec<i64> {
                    let from = if pass == 0 { lap.opening() } else { wraps[pass - 1] as i64 };
                    struck.iter().filter(|&&frame| pass_of(frame) == pass).map(|&frame| frame as i64 - from).collect()
                };
                let second = within(1);
                assert!(second.len() >= 2, "wanted the held arp in {} to step at least twice a pass, got {second:?}", lap.named());
                let parted: Vec<(usize, Vec<i64>)> = (2..=WRAPS).map(|pass| (pass + 1, within(pass))).filter(|(_, steps)| *steps != second).collect();
                assert!(parted.is_empty(), "wanted the held arp's steps in {} on the same frames of every pass after the first wrap, {second:?} into the second; {} passes apart, the first as (pass, frames into it) {:?}", lap.named(), parted.len(), &parted[..parted.len().min(SHOWN)]);
                let first: Vec<i64> = within(0).into_iter().filter(|&frame| frame >= 0).collect();
                let tail: Vec<i64> = second.iter().copied().filter(|&frame| frame >= (-lap.opening()).max(0)).collect();
                assert_eq!(first, tail, "wanted the held arp's steps in {} on the first pass on the frames they take on every later pass, counted from the loop start's grid frame", lap.named());
                let grid: Vec<i64> = (0..).map(|step| (lap.start * 2.0).ceil() / 2.0 + f64::from(step) / 2.0).take_while(|&beat| beat < lap.end).map(|beat| lap.pace.frame(beat) - lap.pace.frame(lap.start)).collect();
                let offset: Vec<i64> = second.iter().zip(&grid).map(|(heard, grid)| heard - grid).collect();
                assert!(offset.iter().all(|&rise| rise >= 0 && rise as usize <= WITHIN) && second.len() == grid.len(), "wanted the held arp's eighth steps in {} on the grid frames of their eighths, {grid:?} into each pass, got {second:?}", lap.named());
            }
        }
    }
}
