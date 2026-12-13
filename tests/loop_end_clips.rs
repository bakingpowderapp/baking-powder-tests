use bp::audio::{Audio, Renderer, Tail};
use bp::project::{Clip, Project, TICKS_PER_BEAT, Track};
use bp::wav::{Depth, Wav, Wave};
use std::f64::consts::TAU;
use std::sync::Arc;
use support::{BLOCK, SILENT, pcm16};

const SECONDS_PER_MINUTE: f64 = 60.0;
const DEFAULT_120: Pace = Pace { bpm: 120.0, rate: 48_000.0 };
const CD_128: Pace = Pace { bpm: 128.0, rate: 44_100.0 };
const STUDIO_174: Pace = Pace { bpm: 174.0, rate: 48_000.0 };
const HIGH_137: Pace = Pace { bpm: 137.3, rate: 96_000.0 };
const EVERY_PACE: [Pace; 4] = [DEFAULT_120, CD_128, STUDIO_174, HIGH_137];
const FRACTIONAL: [Pace; 3] = [CD_128, STUDIO_174, HIGH_137];
const EXPORTED: [Pace; 2] = [DEFAULT_120, STUDIO_174];
const BEAT: i32 = TICKS_PER_BEAT;
const LOOP: (i32, i32) = (4 * BEAT, 8 * BEAT);
const OFF_BEAT_LOOP: (i32, i32) = (4 * BEAT + BEAT / 2, 8 * BEAT + BEAT / 4);
const LOOPS: [(i32, i32); 2] = [LOOP, OFF_BEAT_LOOP];
const WRAPS: usize = 24;
const EXPORTED_PASSES: usize = 8;
const LAPS_BEFORE_OFF: usize = 3;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const FADE: usize = 64;
const STOPPED_FOR: usize = 4 * FADE;
const STOP_BEAT: i32 = 4;
const HELD: &str = "held";
const TONE: &str = "tone";
const WAVE_RATE: f64 = 44_100.0;
const WAVE_SECONDS: f64 = 8.0;
const TONE_HZ: f64 = 441.0;
const QUARTER: i16 = 8_192;
const LEVEL: f32 = 0.25;
const RIPPLE: f32 = 0.25;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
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

    fn frames(self, beats: f64) -> usize {
        (beats * self.frames_per_beat() + 0.5).floor() as usize
    }

    fn named(self) -> String {
        format!("{} bpm at {} Hz", self.bpm, self.rate)
    }
}

#[derive(Clone, Copy)]
struct Lap {
    pace: Pace,
    from: f64,
    start: f64,
    end: f64,
}

impl Lap {
    fn of(pace: Pace, (start, end): (i32, i32), from: i32) -> Lap {
        Lap { pace, from: beats(from), start: beats(start), end: beats(end) }
    }

    fn one_frame_past(pace: Pace, (start, end): (i32, i32)) -> Lap {
        let past = (pace.frames(beats(end)) + 1) as f64 / pace.frames_per_beat();
        Lap { pace, from: beats(start), start: beats(start), end: past }
    }

    fn range(self) -> Option<(f64, f64)> {
        Some((self.start, self.end))
    }

    fn pass(self) -> usize {
        self.pace.frames(self.end) - self.pace.frames(self.start)
    }

    fn wraps(self, count: usize) -> Vec<usize> {
        let first = self.pace.frames(self.end) - self.pace.frames(self.from);
        (0..count).map(|lap| first + lap * self.pass()).collect()
    }

    fn starts(self, count: usize) -> Vec<usize> {
        std::iter::once(self.pace.frames(self.start) - self.pace.frames(self.from)).chain(self.wraps(count)).collect()
    }

    fn heard(self, count: usize) -> usize {
        self.wraps(count).last().map_or(0, |&wrap| wrap) + self.pass() / 2
    }

    fn named(self) -> String {
        format!("a loop over beats {} to {} at {}, played from beat {}", self.start, self.end, self.pace.named(), self.from)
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

    fn named(self) -> String {
        match self {
            Blocks::Even => format!("even blocks of {BLOCK}"),
            Blocks::Ragged => format!("ragged blocks of {RAGGED:?}"),
        }
    }
}

struct Player {
    audio: Audio,
    renderer: Renderer,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Player {
    fn new(project: &Project, pace: Pace, range: Option<(f64, f64)>, from: f64) -> Player {
        let (mut audio, mut renderer) = Audio::open(pace.rate, MAX_FRAMES, support::inline());
        renderer.patient();
        audio.sync(project, None, &[], &waves());
        audio.set_loop(range);
        audio.play(from);
        Player { audio, renderer, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES] }
    }

    fn looping(project: &Project, lap: Lap) -> Player {
        Player::new(project, lap.pace, lap.range(), lap.from)
    }

    fn straight(project: &Project, lap: Lap) -> Player {
        Player::new(project, lap.pace, None, lap.from)
    }

    fn take(&mut self, frames: usize, sizes: &mut dyn Iterator<Item = usize>, heard: &mut [Vec<f32>; 2]) {
        let mut done = 0;
        while done < frames {
            let n = sizes.next().unwrap_or(BLOCK).min(frames - done);
            self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
            heard[0].extend_from_slice(&self.left[..n]);
            heard[1].extend_from_slice(&self.right[..n]);
            done += n;
        }
    }

    fn heard(&mut self, frames: usize, blocks: Blocks) -> [Vec<f32>; 2] {
        let mut heard = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
        self.take(frames, &mut *blocks.sizes(), &mut heard);
        heard
    }

    fn wraps(&self) -> usize {
        usize::from(self.audio.position().wraps)
    }
}

fn beats(ticks: i32) -> f64 {
    f64::from(ticks) / f64::from(TICKS_PER_BEAT)
}

fn held() -> Arc<Wave> {
    Arc::new(Wave::sound(String::from(HELD), WAVE_RATE, 1, Depth::Pcm16, pcm16(vec![QUARTER; (WAVE_SECONDS * WAVE_RATE) as usize])))
}

fn tone() -> Arc<Wave> {
    let pcm = (0..(WAVE_SECONDS * WAVE_RATE) as usize).map(|frame| (f64::from(QUARTER) * (TAU * TONE_HZ * frame as f64 / WAVE_RATE).cos()).round() as i16).collect();
    Arc::new(Wave::sound(String::from(TONE), WAVE_RATE, 1, Depth::Pcm16, pcm16(pcm)))
}

fn waves() -> [Arc<Wave>; 2] {
    [held(), tone()]
}

fn clip(start: i32, length: i32, name: &str) -> Clip {
    Clip::audio(start, length, String::from(name), String::from(name))
}

fn song(pace: Pace, tracks: Vec<Vec<Clip>>) -> Project {
    let mut project = Project::new();
    project.bpm = pace.bpm;
    project.metronome = false;
    project.tracks = tracks.into_iter().map(|clips| Track { clips, ..Track::audio() }).collect();
    project
}

fn on_the_end(range: (i32, i32)) -> Clip {
    clip(range.1, BEAT, HELD)
}

fn on_the_start(range: (i32, i32)) -> Clip {
    clip(range.0, BEAT, TONE)
}

fn slice(heard: &[Vec<f32>; 2], from: usize, len: usize) -> [Vec<f32>; 2] {
    [0, 1].map(|channel| heard[channel][from..from + len].to_vec())
}

fn after(wraps: &[usize], frame: usize) -> Option<(usize, usize)> {
    let lap = wraps.partition_point(|&wrap| wrap <= frame);
    lap.checked_sub(1).map(|index| (index + 1, frame - wraps[index]))
}

fn apart(got: &[Vec<f32>; 2], wanted: &[Vec<f32>; 2]) -> Vec<usize> {
    (0..got[0].len().min(wanted[0].len())).filter(|&frame| (0..2).any(|channel| got[channel][frame].to_bits() != wanted[channel][frame].to_bits())).collect()
}

fn gap(got: &[Vec<f32>; 2], wanted: &[Vec<f32>; 2], frame: usize) -> f32 {
    (0..2).map(|channel| (got[channel][frame] - wanted[channel][frame]).abs()).fold(0.0, f32::max)
}

fn alike(got: &[Vec<f32>; 2], wanted: &[Vec<f32>; 2], wraps: &[usize], what: &str) {
    assert_eq!(got[0].len(), wanted[0].len(), "wanted {what} as long as what it is held to");
    let parted = apart(got, wanted);
    let Some(&worst) = parted.iter().max_by(|&&a, &&b| gap(got, wanted, a).total_cmp(&gap(got, wanted, b))) else {
        return;
    };
    let mut struck: Vec<usize> = parted.iter().filter_map(|&frame| after(wraps, frame)).map(|(wrap, _)| wrap).collect();
    struck.dedup();
    let first = parted[0];
    let run = parted.iter().take_while(|&&frame| after(wraps, frame).map(|(wrap, _)| wrap) == after(wraps, first).map(|(wrap, _)| wrap)).count();
    let shown: Vec<(usize, Option<(usize, usize)>, f32, f32)> = parted.iter().take(SHOWN).map(|&frame| (frame, after(wraps, frame), got[0][frame], wanted[0][frame])).collect();
    panic!(
        "wanted {what}, sample for sample; {} frames apart after {} of {} wraps, {run} of them after the first, the first as (frame, (wrap, frames after it), got, wanted) {shown:?}; the worst {} apart at frame {worst}, {:?} as (wrap, frames after it)",
        parted.len(),
        struck.len(),
        wraps.len(),
        gap(got, wanted, worst),
        after(wraps, worst)
    );
}

fn every_pass(heard: &[Vec<f32>; 2], starts: &[usize], wanted: &[Vec<f32>; 2], skip: usize, what: &str) {
    let parted: Vec<(usize, usize, usize, f32)> = starts
        .iter()
        .enumerate()
        .filter_map(|(pass, &start)| {
            let len = wanted[0].len().min(heard[0].len().saturating_sub(start));
            let (got, held) = (slice(heard, start + skip, len - skip), slice(wanted, skip, len - skip));
            let apart = apart(&got, &held);
            let worst = apart.iter().map(|&frame| gap(&got, &held, frame)).fold(0.0, f32::max);
            apart.first().map(|&first| (pass + 1, skip + first, apart.len(), worst))
        })
        .collect();
    assert!(parted.is_empty(), "wanted {what}, sample for sample from frame {skip} of every pass; {} of {} passes apart, the first as (pass, first frame apart in it, frames apart, the worst gap) {:?}", parted.len(), starts.len(), &parted[..parted.len().min(SHOWN)]);
}

fn unheard(with: &Project, without: &Project, lap: Lap, blocks: Blocks, what: &str) -> [Vec<f32>; 2] {
    let frames = lap.heard(WRAPS);
    let mut player = Player::looping(with, lap);
    let got = player.heard(frames, blocks);
    assert_eq!(player.wraps(), WRAPS, "wanted {} to wrap {WRAPS} times in {frames} frames, it wrapped {} times", lap.named(), player.wraps());
    let wanted = Player::looping(without, lap).heard(frames, blocks);
    alike(&got, &wanted, &lap.wraps(WRAPS), &format!("{what} in {} in {}, through {WRAPS} wraps, to sound as the song without it", lap.named(), blocks.named()));
    got
}

fn never_heard_beside_the_start(pace: Pace, blocks: Blocks) {
    for range in LOOPS {
        let with = song(pace, vec![vec![on_the_start(range)], vec![on_the_end(range)]]);
        let without = song(pace, vec![vec![on_the_start(range)], Vec::new()]);
        unheard(&with, &without, Lap::of(pace, range, 0), blocks, "a held clip on the loop end, a tone on the loop start on the track above");
    }
}

fn steepest(heard: &[f32], from: usize, to: usize) -> (usize, f32) {
    (from..to).map(|frame| (frame, (heard[frame + 1] - heard[frame]).abs())).fold((from, 0.0), |worst, next| if next.1 > worst.1 { next } else { worst })
}

fn smooth_wraps(heard: &[Vec<f32>; 2], wraps: &[usize], around: (usize, usize), what: &str) {
    let allowed = (1.0 + RIPPLE) * LEVEL / FADE as f32;
    let ceiling = (1.0 + RIPPLE) * LEVEL;
    for (lap, &wrap) in wraps.iter().enumerate() {
        let (frame, step) = steepest(&heard[0], wrap - around.0, wrap + around.1);
        assert!(step <= allowed, "wanted {what} to cross wrap {} at frame {wrap} without a step over {allowed}, a clip edge's step, got {step} from frame {frame}, {} frames from the wrap", lap + 1, frame as i64 - wrap as i64);
        let loudest = heard[0][wrap - around.0..wrap + around.1].iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
        assert!(loudest <= ceiling, "wanted {what} never over {ceiling} around wrap {} at frame {wrap}, got {loudest}", lap + 1);
    }
}

fn exported(project: &Project, span: (i32, i32), tail: Tail) -> Vec<u8> {
    support::bounce(project, &waves(), span, tail).expect("wanted the loop region to export")
}

fn encoded(heard: &[Vec<f32>; 2]) -> Vec<u8> {
    let mut file = Wav::new(heard[0].len());
    file.append(&heard[0], &heard[1]);
    file.finish()
}

fn frames_of(bytes: &[u8]) -> &[[u8; BYTES_PER_FRAME]] {
    bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0
}

fn stopped(project: &Project, pace: Pace, at: usize) -> [Vec<f32>; 2] {
    let mut player = Player::new(project, pace, None, 0.0);
    let mut sizes = Blocks::Even.sizes();
    let mut heard = [Vec::new(), Vec::new()];
    player.take(at, &mut *sizes, &mut heard);
    player.audio.stop();
    player.take(STOPPED_FOR, &mut *sizes, &mut heard);
    heard
}

#[test]
fn a_clip_on_the_loop_end_is_never_heard_at_any_wrap() {
    let with = song(DEFAULT_120, vec![vec![on_the_start(LOOP)], vec![on_the_end(LOOP)]]);
    let without = song(DEFAULT_120, vec![vec![on_the_start(LOOP)], Vec::new()]);
    unheard(&with, &without, Lap::of(DEFAULT_120, LOOP, 0), Blocks::Even, "a held clip on the loop end, a tone on the loop start on the track above");
}

#[test]
fn a_clip_on_the_loop_end_after_clips_on_the_same_track_is_never_heard_at_any_wrap() {
    let leading = vec![on_the_start(LOOP), clip(LOOP.1 - BEAT, BEAT, HELD)];
    let with = song(DEFAULT_120, vec![[leading.clone(), vec![on_the_end(LOOP)]].concat()]);
    let without = song(DEFAULT_120, vec![leading]);
    unheard(&with, &without, Lap::of(DEFAULT_120, LOOP, 0), Blocks::Even, "a held clip on the loop end, right after a held clip ending on it and a tone on the loop start, all on one track");
}

#[test]
fn a_clip_on_the_loop_end_is_never_heard_at_128_bpm_and_44_1_khz() {
    never_heard_beside_the_start(CD_128, Blocks::Even);
}

#[test]
fn a_clip_on_the_loop_end_is_never_heard_at_174_bpm_and_48_khz() {
    never_heard_beside_the_start(STUDIO_174, Blocks::Even);
}

#[test]
fn a_clip_on_the_loop_end_is_never_heard_at_137_3_bpm_and_96_khz() {
    never_heard_beside_the_start(HIGH_137, Blocks::Even);
}

#[test]
fn ragged_blocks_never_hear_a_clip_on_the_loop_end_and_match_even_blocks() {
    for pace in EVERY_PACE {
        never_heard_beside_the_start(pace, Blocks::Ragged);
        let lap = Lap::of(pace, LOOP, 0);
        let project = song(pace, vec![vec![on_the_start(LOOP)], vec![on_the_end(LOOP)]]);
        let ragged = Player::looping(&project, lap).heard(lap.heard(WRAPS), Blocks::Ragged);
        let even = Player::looping(&project, lap).heard(lap.heard(WRAPS), Blocks::Even);
        alike(&ragged, &even, &lap.wraps(WRAPS), &format!("{} in {} to sound as in {}", lap.named(), Blocks::Ragged.named(), Blocks::Even.named()));
    }
}

#[test]
fn a_clip_on_the_loop_start_sounds_every_pass_from_its_first_sample_with_only_its_own_edge() {
    let lap = Lap::of(DEFAULT_120, LOOP, 0);
    let project = song(DEFAULT_120, vec![vec![on_the_start(LOOP)]]);
    let frames = lap.heard(WRAPS);
    let looped = Player::looping(&project, lap).heard(frames, Blocks::Even);
    let opening = DEFAULT_120.frames(lap.start);
    let straight = Player::straight(&project, lap).heard(opening + lap.pass(), Blocks::Even);
    let starts = lap.starts(WRAPS);
    let late: Vec<(usize, usize, f32, f32)> = starts.iter().enumerate().filter(|&(_, &start)| looped[0][start - 1].abs() > SILENT || looped[0][start].abs() <= SILENT).map(|(pass, &start)| (pass + 1, start, looped[0][start - 1], looped[0][start])).collect();
    assert!(late.is_empty(), "wanted a tone on the loop start of {} heard first on the first frame of every pass, silent the frame before; {} passes not, the first as (pass, frame, the frame before, the first frame) {:?}", lap.named(), late.len(), &late[..late.len().min(SHOWN)]);
    every_pass(&looped, &starts, &slice(&straight, opening, lap.pass()), 0, &format!("a tone on the loop start of {} to sound on every pass as it does played straight through, with only its own edge", lap.named()));
}

#[test]
fn a_clip_on_the_loop_start_sounds_alike_on_every_pass_at_fractional_tempos() {
    for pace in FRACTIONAL {
        for range in LOOPS {
            let lap = Lap::of(pace, range, range.0);
            let project = song(pace, vec![vec![on_the_start(range)]]);
            let looped = Player::looping(&project, lap).heard(lap.heard(WRAPS), Blocks::Even);
            let straight = Player::straight(&project, lap).heard(lap.pass(), Blocks::Even);
            let silent: Vec<usize> = lap.starts(WRAPS).iter().copied().filter(|&start| looped[0][start].abs() <= SILENT).collect();
            assert!(silent.is_empty(), "wanted a tone on the loop start of {} heard on the first frame of every pass, silent at frames {:?}", lap.named(), &silent[..silent.len().min(SHOWN)]);
            every_pass(&looped, &lap.starts(WRAPS), &straight, 0, &format!("a tone on the loop start of {} to sound on every pass as it does with the loop off", lap.named()));
        }
    }
}

#[test]
fn a_clip_across_the_loop_end_plays_to_the_wrap_then_fades_out_within_a_clip_edge() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            let lap = Lap::of(pace, range, range.0);
            let project = song(pace, vec![vec![clip(range.1 - BEAT, 2 * BEAT, HELD)]]);
            let looped = Player::looping(&project, lap).heard(lap.heard(WRAPS), Blocks::Even);
            let straight = Player::straight(&project, lap).heard(lap.pass(), Blocks::Even);
            let wraps = lap.wraps(WRAPS);
            let what = format!("a held clip from a beat before the loop end to a beat after it in {}", lap.named());
            every_pass(&looped, &lap.starts(WRAPS), &straight, FADE, &format!("{what} to play up to every wrap as it does with the loop off, and be silent from {FADE} frames past it"));
            every_pass(&looped, &wraps[1..], &slice(&looped, wraps[0], lap.pass()), 0, &format!("{what} to sound the same on every pass after the first wrap"));
            smooth_wraps(&looped, &wraps, (FADE, 2 * FADE), &what);
        }
    }
}

#[test]
fn a_clip_over_the_whole_loop_restarts_at_the_loop_start_on_every_pass() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            let lap = Lap::of(pace, range, range.0);
            let over = |name: &str| song(pace, vec![vec![clip(range.0 - BEAT, range.1 - range.0 + 2 * BEAT, name)]]);
            let toned = over(TONE);
            let looped = Player::looping(&toned, lap).heard(lap.heard(WRAPS), Blocks::Even);
            let straight = Player::straight(&toned, lap).heard(lap.pass(), Blocks::Even);
            let wraps = lap.wraps(WRAPS);
            let what = format!("a tone from a beat before the loop start to a beat after the loop end in {}", lap.named());
            every_pass(&looped, &lap.starts(WRAPS), &straight, FADE, &format!("{what} to restart from the loop start on every pass as it plays from there with the loop off"));
            every_pass(&looped, &wraps[1..], &slice(&looped, wraps[0], lap.pass()), 0, &format!("{what} to sound the same on every pass after the first wrap"));
            let held = Player::looping(&over(HELD), lap).heard(lap.heard(WRAPS), Blocks::Even);
            smooth_wraps(&held, &wraps, (FADE, 2 * FADE), &format!("a held clip from a beat before the loop start to a beat after the loop end in {}", lap.named()));
        }
    }
}

#[test]
fn a_clip_ending_on_the_loop_end_ends_on_every_pass_as_it_does_without_the_loop() {
    for pace in EVERY_PACE {
        for range in LOOPS {
            let lap = Lap::of(pace, range, range.0);
            let project = song(pace, vec![vec![clip(range.1 - BEAT, BEAT, TONE)]]);
            let looped = Player::looping(&project, lap).heard(lap.heard(WRAPS), Blocks::Even);
            let straight = Player::straight(&project, lap).heard(lap.pass(), Blocks::Even);
            let silent: Vec<usize> = lap.wraps(WRAPS).iter().copied().filter(|&wrap| looped[0][wrap - 1].abs() <= SILENT).collect();
            assert!(silent.is_empty(), "wanted a tone ending on the loop end of {} still heard on the last frame before every wrap, silent at frames {:?}", lap.named(), &silent[..silent.len().min(SHOWN)]);
            every_pass(&looped, &lap.starts(WRAPS), &straight, 0, &format!("a tone ending on the loop end of {} to sound on every pass, wrap included, as it does with the loop off", lap.named()));
        }
    }
}

#[test]
fn a_clip_one_frame_before_the_loop_end_sounds_on_that_frame_and_never_swells_past_the_wrap() {
    for pace in EVERY_PACE {
        let lap = Lap::one_frame_past(pace, LOOP);
        let project = song(pace, vec![vec![on_the_end(LOOP)]]);
        let frames = lap.heard(WRAPS);
        let mut player = Player::looping(&project, lap);
        let heard = player.heard(frames, Blocks::Even);
        assert_eq!(player.wraps(), WRAPS, "wanted {} to wrap {WRAPS} times in {frames} frames, it wrapped {} times", lap.named(), player.wraps());
        let wraps = lap.wraps(WRAPS);
        let edge = (1.0 + RIPPLE) * LEVEL / FADE as f32;
        let missed: Vec<usize> = wraps.iter().map(|&wrap| wrap - 1).filter(|&frame| heard[0][frame].abs() <= SILENT).collect();
        assert!(missed.is_empty(), "wanted a held clip starting one frame before the end of {} heard on that frame before every wrap, silent at frames {:?}", lap.named(), &missed[..missed.len().min(SHOWN)]);
        let swells: Vec<(usize, usize, f32)> = wraps.iter().flat_map(|&wrap| (wrap..wrap + FADE).map(move |frame| (wrap, frame))).filter(|&(_, frame)| heard[0][frame].abs() > edge).map(|(wrap, frame)| (wrap, frame - wrap, heard[0][frame])).collect();
        let loudest = swells.iter().map(|&(_, _, sample)| sample.abs()).fold(0.0f32, f32::max);
        assert!(swells.is_empty(), "wanted a held clip starting one frame before the end of {} never louder past a wrap than a clip edge's first step, {edge}; {} frames over it after {} wraps, the first as (wrap, frames after it, level) {:?}, the loudest {loudest}", lap.named(), swells.len(), wraps.len(), &swells[..swells.len().min(SHOWN)]);
        let near = |frame: usize| wraps.iter().any(|&wrap| (wrap - 1..wrap + FADE).contains(&frame));
        let stray: Vec<(usize, Option<(usize, usize)>, f32)> = (0..frames).filter(|&frame| !near(frame) && heard[0][frame].abs() > SILENT).map(|frame| (frame, after(&wraps, frame), heard[0][frame])).collect();
        assert!(stray.is_empty(), "wanted a held clip starting one frame before the end of {} heard only from that frame to {FADE} frames past each wrap; {} frames heard elsewhere, the first as (frame, (wrap, frames after it), level) {:?}", lap.named(), stray.len(), &stray[..stray.len().min(SHOWN)]);
    }
}

#[test]
fn with_the_loop_cleared_a_clip_on_the_old_loop_end_plays_in_full() {
    for pace in EVERY_PACE {
        let lap = Lap::of(pace, LOOP, 0);
        let project = song(pace, vec![vec![on_the_start(LOOP)], vec![clip(LOOP.1, BEAT, TONE)]]);
        let frames = pace.frames(beats(LOOP.1 + 2 * BEAT));
        let mut cleared = Player::looping(&project, lap);
        cleared.audio.set_loop(None);
        let heard = cleared.heard(frames, Blocks::Even);
        assert_eq!(cleared.wraps(), 0, "wanted no wrap at {} once the loop is cleared", pace.named());
        let end = pace.frames(lap.end);
        assert!(heard[0][end - 1].abs() <= SILENT && heard[0][end].abs() > SILENT, "wanted a tone on the old loop end at frame {end} heard from its first frame with the loop cleared at {}, got {} the frame before and {} on it", pace.named(), heard[0][end - 1], heard[0][end]);
        let never = Player::straight(&project, lap).heard(frames, Blocks::Even);
        alike(&heard, &never, &[], &format!("a tone on the old end of a cleared loop at {} to play as it does in a song never looped", pace.named()));
    }
}

#[test]
fn a_loop_turned_off_mid_pass_lets_the_clip_on_its_end_play_in_full() {
    for pace in EVERY_PACE {
        let lap = Lap::of(pace, LOOP, LOOP.0);
        let project = song(pace, vec![vec![on_the_start(LOOP)], vec![clip(LOOP.1, BEAT, TONE)]]);
        let mut player = Player::looping(&project, lap);
        let mut sizes = Blocks::Ragged.sizes();
        let mut heard = [Vec::new(), Vec::new()];
        player.take(lap.heard(LAPS_BEFORE_OFF), &mut *sizes, &mut heard);
        player.audio.set_loop(None);
        let last = lap.wraps(LAPS_BEFORE_OFF)[LAPS_BEFORE_OFF - 1];
        let reach = lap.pass() + pace.frames(2.0);
        player.take(last + reach - heard[0].len(), &mut *sizes, &mut heard);
        assert_eq!(player.wraps(), LAPS_BEFORE_OFF, "wanted {} to wrap {LAPS_BEFORE_OFF} times, then never once the loop is off, it wrapped {} times", lap.named(), player.wraps());
        let end = last + lap.pass();
        assert!(heard[0][end].abs() > SILENT, "wanted a tone on the old loop end heard on its first frame, frame {end}, once the loop is off at {}, got {}", pace.named(), heard[0][end]);
        let straight = Player::straight(&project, lap).heard(reach, Blocks::Ragged);
        alike(&slice(&heard, last, reach), &straight, &[], &format!("the pass after {LAPS_BEFORE_OFF} wraps of {}, the loop turned off halfway, to play on through the tone on the old loop end as a song never looped", lap.named()));
    }
}

#[test]
fn an_export_of_the_loop_region_never_rings_the_clip_on_its_end() {
    for pace in EXPORTED {
        for tail in [Tail::Cut, Tail::Rings] {
            for range in LOOPS {
                let with = exported(&song(pace, vec![vec![on_the_start(range)], vec![on_the_end(range)]]), range, tail);
                let without = exported(&song(pace, vec![vec![on_the_start(range)], Vec::new()]), range, tail);
                let song_frames = pace.frames(beats(range.1) - beats(range.0));
                let (with_frames, without_frames) = (frames_of(&with), frames_of(&without));
                let first = with_frames.iter().zip(without_frames).position(|(a, b)| a != b);
                assert!(
                    with == without,
                    "wanted an export of beats {} to {} at {} with {tail:?} the same with a held clip on its end as without it; {} frames against {}, the first apart at frame {first:?}, {:?} frames past the end at {song_frames}",
                    beats(range.0),
                    beats(range.1),
                    pace.named(),
                    with_frames.len(),
                    without_frames.len(),
                    first.map(|frame| frame as i64 - song_frames as i64)
                );
            }
        }
    }
}

#[test]
fn an_export_of_the_loop_region_matches_every_live_pass_of_the_loop() {
    for pace in EXPORTED {
        for range in LOOPS {
            let project = song(pace, vec![vec![on_the_start(range), clip(range.0 + 2 * BEAT, BEAT, TONE)], vec![on_the_end(range)]]);
            let file = exported(&project, range, Tail::Rings);
            let lap = Lap::of(pace, range, range.0);
            let starts = lap.starts(EXPORTED_PASSES - 1);
            let live = encoded(&Player::looping(&project, lap).heard(lap.wraps(EXPORTED_PASSES)[EXPORTED_PASSES - 1], Blocks::Ragged));
            let (live, file) = (frames_of(&live), frames_of(&file));
            assert!(file.len() >= lap.pass(), "wanted the export of {} at least a pass of {} frames long, got {}", lap.named(), lap.pass(), file.len());
            let parted: Vec<(usize, usize)> = starts.iter().enumerate().filter_map(|(pass, &start)| live[start..start + lap.pass()].iter().zip(&file[..lap.pass()]).position(|(a, b)| a != b).map(|frame| (pass + 1, frame))).collect();
            assert!(parted.is_empty(), "wanted every live pass of {} to match the export of its region with its tail ringing, byte for byte; {} of {} passes apart, the first as (pass, first frame apart in it) {:?}", lap.named(), parted.len(), starts.len(), &parted[..parted.len().min(SHOWN)]);
        }
    }
}

#[test]
fn stopping_on_a_clips_first_frame_never_starts_it() {
    for pace in EVERY_PACE {
        let at = pace.frames(f64::from(STOP_BEAT));
        let with = stopped(&song(pace, vec![vec![clip(STOP_BEAT * BEAT, BEAT, HELD)]]), pace, at);
        let without = stopped(&song(pace, vec![Vec::new()]), pace, at);
        alike(&with, &without, &[at], &format!("a held clip on beat {STOP_BEAT} at {}, stopped on its first frame {at}, to sound as no clip at all", pace.named()));
    }
}

#[test]
fn stopping_a_frame_into_a_clip_fades_it_from_that_frame_and_never_swells() {
    for pace in EVERY_PACE {
        let at = pace.frames(f64::from(STOP_BEAT)) + 1;
        let heard = stopped(&song(pace, vec![vec![clip(STOP_BEAT * BEAT, BEAT, HELD)]]), pace, at);
        let edge = (1.0 + RIPPLE) * LEVEL / FADE as f32;
        assert!(heard[0][at - 1].abs() > SILENT, "wanted a held clip on beat {STOP_BEAT} at {} heard on its one frame before the stop, frame {}, got {}", pace.named(), at - 1, heard[0][at - 1]);
        let swells: Vec<(usize, f32)> = (at..at + FADE).filter(|&frame| heard[0][frame].abs() > edge).map(|frame| (frame - at, heard[0][frame])).collect();
        let loudest = swells.iter().map(|&(_, sample)| sample.abs()).fold(0.0f32, f32::max);
        assert!(swells.is_empty(), "wanted a held clip stopped one frame in at {} never louder after the stop than a clip edge's first step, {edge}; {} frames over it, the first as (frames after the stop, level) {:?}, the loudest {loudest}", pace.named(), swells.len(), &swells[..swells.len().min(SHOWN)]);
        let stray: Vec<(usize, f32)> = (0..heard[0].len()).filter(|&frame| !(at - 1..at + FADE).contains(&frame) && heard[0][frame].abs() > SILENT).map(|frame| (frame, heard[0][frame])).collect();
        assert!(stray.is_empty(), "wanted a held clip stopped one frame in at {} heard only from that frame to {FADE} frames past the stop at {at}, heard at (frame, level) {:?}", pace.named(), &stray[..stray.len().min(SHOWN)]);
    }
}
