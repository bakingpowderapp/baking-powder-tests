use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer, Tail};
use bp::core::Params;
use bp::division::Division;
use bp::project::{BEATS_PER_BAR, Clip, Note, Project, Row, TICKS_PER_BAR, TICKS_PER_BEAT, Track, VELOCITY};
use bp::wav::{Depth, Wav, Wave};
use std::sync::Arc;
use support::{BLOCK, Onsets, WITHIN, core_layer, midi, pcm16};

const MINUTES: f64 = 10.0;
const SECONDS_PER_MINUTE: f64 = 60.0;
const CD_128: Pace = Pace { bpm: 128.0, rate: 44_100.0 };
const STUDIO_174: Pace = Pace { bpm: 174.0, rate: 48_000.0 };
const HIGH_137: Pace = Pace { bpm: 137.3, rate: 96_000.0 };
const PACES: [Pace; 3] = [CD_128, STUDIO_174, HIGH_137];
const TIE_FREE: [Pace; 2] = [STUDIO_174, HIGH_137];
const CD_RATE: f64 = 44_100.0;
const STUDIO_RATE: f64 = 48_000.0;
const BAR: usize = BEATS_PER_BAR as usize;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const KEY: u8 = 60;
const NOTE_BEATS: f32 = 0.25;
const ENVELOPE_MS: f64 = 1.0;
const CORE_LEVEL: f64 = 0.25;
const EVERY_BEAT: [usize; 4] = [0, 1, 2, 3];
const DOWNBEAT: [usize; 1] = [0];
const BURST_BEAT: usize = 2;
const AROUND_THE_BURST: [usize; 3] = [0, 1, 3];
const BURST: &str = "burst";
const BURST_LEVEL: i16 = 8_192;
const BURST_SECONDS: f64 = 0.01;
const LOOP: (usize, usize) = (8, 24);
const SUMMED: f32 = 1e-6;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SCALE: f32 = 8_388_608.0;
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

    fn frame(self, beat: usize) -> usize {
        (beat as f64 * self.rate * SECONDS_PER_MINUTE / self.bpm).round() as usize
    }

    fn beats(self) -> usize {
        (MINUTES * self.bpm).floor() as usize
    }

    fn heard(self) -> usize {
        self.frame(self.beats()) + (self.frames_per_beat() / 2.0) as usize
    }

    fn minute(self, frame: usize) -> f64 {
        frame as f64 / self.rate / SECONDS_PER_MINUTE
    }

    fn every(self, step: usize) -> Vec<(usize, usize)> {
        (0..=self.beats()).step_by(step).map(|beat| (beat, self.frame(beat))).collect()
    }

    fn named(self) -> String {
        format!("{} bpm at {} Hz", self.bpm, self.rate)
    }
}

struct Player {
    audio: Audio,
    renderer: Renderer,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Player {
    fn new(project: &Project, pace: Pace, waves: &[Arc<Wave>]) -> Player {
        let (mut audio, mut renderer) = Audio::open(pace.rate, MAX_FRAMES, support::inline());
        renderer.patient();
        audio.sync(project, None, &[], waves);
        Player { audio, renderer, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES] }
    }

    fn playing(project: &Project, pace: Pace, waves: &[Arc<Wave>]) -> Player {
        let mut player = Player::new(project, pace, waves);
        player.audio.play(0.0);
        player
    }

    fn arpeggiating(pace: Pace) -> Player {
        let mut player = Player::new(&arp(pace), pace, &[]);
        player.audio.note_on(0, KEY, VELOCITY);
        player.audio.play(0.0);
        player
    }

    fn looping(project: &Project, pace: Pace) -> Player {
        let mut player = Player::new(project, pace, &[]);
        player.audio.set_loop(Some((LOOP.0 as f64, LOOP.1 as f64)));
        player.audio.play(0.0);
        player
    }

    fn render(&mut self, n: usize) -> (&[f32], &[f32]) {
        self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
        (&self.left[..n], &self.right[..n])
    }

    fn onsets(&mut self, frames: usize, mut sizes: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut onsets = Onsets::default();
        while onsets.frame < frames {
            let n = sizes.next().unwrap_or(BLOCK).min(frames - onsets.frame);
            onsets.feed(self.render(n).0);
        }
        onsets.at
    }

    fn even(&mut self, frames: usize) -> Vec<usize> {
        self.onsets(frames, std::iter::repeat(BLOCK))
    }

    fn ragged(&mut self, frames: usize) -> Vec<usize> {
        self.onsets(frames, RAGGED.iter().copied().cycle())
    }
}

fn struck() -> Row {
    let mut patch = Params::DEFAULT;
    patch.amp.attack_ms = ENVELOPE_MS;
    patch.amp.release_ms = ENVELOPE_MS;
    Row::Core(core_layer(CORE_LEVEL, patch))
}

fn bars(pace: Pace) -> i32 {
    (pace.beats() / BAR + 1) as i32
}

fn notes(pace: Pace, beats: &[usize]) -> Track {
    let note = |beat: usize| Note { pitch: KEY, start: beat as f32, length: NOTE_BEATS, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let clip = |bar: i32| Clip { start: bar * TICKS_PER_BAR, length: TICKS_PER_BAR, label: String::new(), notes: beats.iter().copied().map(note).collect(), file: None };
    Track { rack: vec![midi(Arp::DEFAULT), struck()], clips: (0..bars(pace)).map(clip).collect(), ..Track::blank() }
}

fn bursts(pace: Pace, beat: usize) -> Track {
    let clip = |bar: i32| Clip::audio(bar * TICKS_PER_BAR + beat as i32 * TICKS_PER_BEAT, TICKS_PER_BEAT, String::from(BURST), String::from(BURST));
    Track { clips: (0..bars(pace)).map(clip).collect(), ..Track::audio() }
}

fn burst(rate: f64) -> Arc<Wave> {
    Arc::new(Wave::sound(String::from(BURST), rate, 1, Depth::Pcm16, pcm16(vec![BURST_LEVEL; (BURST_SECONDS * rate) as usize])))
}

fn metronome(pace: Pace) -> Project {
    let mut project = Project::new();
    project.bpm = pace.bpm;
    project.metronome = true;
    project
}

fn song(pace: Pace, tracks: Vec<Track>, ticking: bool) -> Project {
    let mut project = metronome(pace);
    project.metronome = ticking;
    project.tracks = tracks;
    project
}

fn arp(pace: Pace) -> Project {
    let rack = vec![midi(Arp { on: true, rate: Division::Quarter, gate: Arp::MIN_GATE, ..Arp::DEFAULT }), struck()];
    song(pace, vec![Track { rack, ..Track::blank() }], false)
}

fn nearest(frames: &[usize], to: usize) -> Option<usize> {
    let at = frames.partition_point(|&frame| frame < to);
    [at.checked_sub(1), Some(at)].into_iter().flatten().filter_map(|index| frames.get(index).copied()).min_by_key(|frame| frame.abs_diff(to))
}

fn apart(frames: &[usize], to: usize) -> usize {
    nearest(frames, to).map_or(usize::MAX, |frame| frame.abs_diff(to))
}

fn report(onsets: &[usize], wanted: &[(usize, usize)], pace: Pace, what: &str) {
    let errors: Vec<(usize, i64)> = wanted.iter().filter_map(|&(beat, frame)| nearest(onsets, frame).map(|at| (beat, at as i64 - frame as i64))).collect();
    let first = errors.first().map_or(0, |&(_, error)| error);
    let (beat, worst) = errors.iter().copied().reduce(|worst, next| if next.1.abs() > worst.1.abs() { next } else { worst }).unwrap_or((0, 0));
    println!("{what}: {} Hz, {} bpm, {} samples per beat, {} onsets, the first {first:+} from its grid frame, the worst {worst:+} at beat {beat}", pace.rate, pace.bpm, pace.frames_per_beat(), onsets.len());
}

fn on_grid(onsets: &[usize], wanted: &[(usize, usize)], pace: Pace, what: &str) {
    report(onsets, wanted, pace, what);
    let frames: Vec<usize> = wanted.iter().map(|&(_, frame)| frame).collect();
    let missed: Vec<(usize, usize, Option<usize>)> = wanted.iter().filter(|&&(_, frame)| apart(onsets, frame) > WITHIN).map(|&(beat, frame)| (beat, frame, nearest(onsets, frame))).collect();
    let stray: Vec<usize> = onsets.iter().copied().filter(|&at| apart(&frames, at) > WITHIN).collect();
    let minute = missed.first().map_or(0.0, |&(_, frame, _)| pace.minute(frame));
    assert!(
        missed.is_empty() && stray.is_empty(),
        "wanted {what} at {} within {WITHIN} of round(beat × {} × 60 / {}) from the start of play, every beat through minute {MINUTES}; {} beats missed, the first as (beat, wanted frame, nearest onset) {:?} at minute {minute:.2}; {} stray onsets, the first at frames {:?}",
        pace.named(),
        pace.rate,
        pace.bpm,
        missed.len(),
        &missed[..missed.len().min(SHOWN)],
        stray.len(),
        &stray[..stray.len().min(SHOWN)]
    );
}

fn in_step(onsets: &[usize], wanted: &[(usize, usize)], pace: Pace, what: &str) {
    report(onsets, wanted, pace, what);
    let rise = onsets.first().zip(wanted.first()).map_or(usize::MAX, |(&at, &(_, frame))| at.wrapping_sub(frame));
    assert!(rise <= WITHIN, "wanted {what} at {} first heard within {WITHIN} of frame {:?}, heard it first at {:?}", pace.named(), wanted.first(), onsets.first());
    let slipped = wanted.iter().zip(onsets).find(|&(&(_, frame), &at)| at != frame + rise);
    if let Some((&(beat, frame), &at)) = slipped {
        panic!("wanted {what} at {} every onset exactly {rise} after its grid frame, as the first is, for ten minutes; beat {beat} at minute {:.2} wanted frame {}, got frame {at}", pace.named(), pace.minute(frame), frame + rise);
    }
    assert_eq!(onsets.len(), wanted.len(), "wanted {what} at {} heard {} times in ten minutes, heard {} times", pace.named(), wanted.len(), onsets.len());
}

fn steady(onsets: &[usize], beats: usize, count: usize, pace: Pace, what: &str) {
    let step = beats as f64 * pace.frames_per_beat();
    let (short, long) = (step.floor() as usize, step.ceil() as usize);
    let gaps: Vec<usize> = onsets.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let (least, most) = (gaps.iter().copied().min().unwrap_or(0), gaps.iter().copied().max().unwrap_or(0));
    println!("{what}: {} Hz, {} bpm, {} samples per beat, {} onsets, gaps from {least} to {most} samples", pace.rate, pace.bpm, pace.frames_per_beat(), onsets.len());
    assert_eq!(onsets.len(), count, "wanted {what} at {} heard {count} times in ten minutes, heard {} times", pace.named(), onsets.len());
    if let Some(index) = gaps.iter().position(|&gap| gap != short && gap != long) {
        panic!("wanted {what} at {} always {short} or {long} frames apart, a step of {step} frames rounded; got {} frames from frame {} to frame {} at minute {:.2}", pace.named(), gaps[index], onsets[index], onsets[index + 1], pace.minute(onsets[index]));
    }
    assert!(least == short && most == long, "wanted {what} at {} both {short} and {long} frames apart over ten minutes, as a step of {step} frames needs, got gaps only from {least} to {most}", pace.named());
}

fn alike(ragged: &[usize], even: &[usize], pace: Pace) -> Option<String> {
    let parted: Vec<(usize, usize, usize)> = ragged.iter().zip(even).enumerate().filter(|(_, (a, b))| a != b).map(|(index, (&a, &b))| (index, a, b)).collect();
    let minute = parted.first().map_or(0.0, |&(_, frame, _)| pace.minute(frame));
    (!parted.is_empty() || ragged.len() != even.len()).then(|| format!("at {} {} ragged and {} even onsets, {} apart, the first as (onset, ragged frame, even frame) {:?} from minute {minute:.2}", pace.named(), ragged.len(), even.len(), parted.len(), &parted[..parted.len().min(SHOWN)]))
}

fn same_in_any_blocks(parted: impl IntoIterator<Item = String>, what: &str) {
    let parted: Vec<String> = parted.into_iter().collect();
    assert!(parted.is_empty(), "wanted {what} on the same frames in ragged blocks as in blocks of {BLOCK} for ten minutes; {}", parted.join("; "));
}

fn passes(pace: Pace) -> Vec<(usize, usize)> {
    let (start, end) = LOOP;
    let (first, pass, ten) = (pace.frame(end), pace.frame(end) - pace.frame(start), pace.frame(pace.beats()));
    let opening = (0..end).map(|beat| pace.frame(beat));
    let laps = (0..).flat_map(|lap| (start..end).map(move |beat| first + lap * pass + pace.frame(beat) - pace.frame(start)));
    opening.chain(laps).take_while(|&frame| frame <= ten).enumerate().collect()
}

fn wraps(pace: Pace, rendered: usize) -> u16 {
    let (start, end) = LOOP;
    let (first, pass) = (pace.frame(end), pace.frame(end) - pace.frame(start));
    (0..).take_while(|lap| first + lap * pass <= rendered).count() as u16
}

fn looped(project: &Project, pace: Pace, what: &str) {
    let wanted = passes(pace);
    let rendered = wanted.last().map_or(0, |&(_, frame)| frame) + (pace.frames_per_beat() / 2.0) as usize;
    let mut player = Player::looping(project, pace);
    let onsets = player.even(rendered);
    in_step(&onsets, &wanted, pace, what);
    let (heard, counted) = (player.audio.position().wraps, wraps(pace, rendered));
    assert_eq!(heard, counted, "wanted the loop over beats {LOOP:?} at {} to wrap {counted} times in ten minutes, every pass {} frames, it wrapped {heard} times", pace.named(), pace.frame(LOOP.1) - pace.frame(LOOP.0));
}

fn mixed(pace: Pace) -> [Vec<usize>; 3] {
    let waves = [burst(CD_RATE)];
    let together = song(pace, vec![notes(pace, &DOWNBEAT), bursts(pace, 0)], true);
    let alone = [song(pace, vec![notes(pace, &[]), Track::audio()], true), song(pace, vec![notes(pace, &DOWNBEAT), Track::audio()], false), song(pace, vec![notes(pace, &[]), bursts(pace, 0)], false)];
    let mut mix = Player::playing(&together, pace, &waves);
    let mut parts = alone.map(|project| Player::playing(&project, pace, &waves));
    let mut heard: [Onsets; 3] = std::array::from_fn(|_| Onsets::default());
    let (total, mut done, mut worst) = (pace.heard(), 0, (0, 0.0f32));
    while done < total {
        let n = BLOCK.min(total - done);
        let mut rest = mix.render(n).0.to_vec();
        for (part, onsets) in parts.iter_mut().zip(heard.iter_mut()) {
            let (left, _) = part.render(n);
            onsets.feed(left);
            rest.iter_mut().zip(left).for_each(|(rest, part)| *rest -= part);
        }
        for (index, rest) in rest.iter().enumerate() {
            if rest.abs() > worst.1 {
                worst = (done + index, rest.abs());
            }
        }
        done += n;
    }
    let (frame, delta) = worst;
    assert!(delta <= SUMMED, "wanted the metronome, the notes and the burst played together at {} to sum to each played alone within {SUMMED} for ten minutes, got {delta} apart at frame {frame}, minute {:.2}", pace.named(), pace.minute(frame));
    heard.map(|onsets| onsets.at)
}

fn strikes(onsets: &[usize]) -> Vec<usize> {
    let rise = onsets.first().copied().unwrap_or(0);
    onsets.iter().map(|&at| at - rise).collect()
}

fn same_frames(pace: Pace, what: &str, leader: &[usize], follower: &[usize]) {
    let downbeats = pace.every(BAR);
    let parted: Vec<(usize, usize, usize, usize)> = downbeats.iter().enumerate().filter_map(|(bar, &(_, frame))| Some((bar, frame, *leader.get(bar)?, *follower.get(bar)?))).filter(|&(_, frame, lead, follow)| lead != frame || follow != frame).collect();
    let last = downbeats.len() - 1;
    let mark = (downbeats[last].1, leader.get(last), follower.get(last));
    println!("{what}: {} Hz, {} bpm, {} samples per beat, {} downbeats, {} apart, the last downbeat at frame {} struck at {:?} and {:?}", pace.rate, pace.bpm, pace.frames_per_beat(), downbeats.len(), parted.len(), mark.0, mark.1, mark.2);
    assert_eq!((leader.len(), follower.len()), (downbeats.len(), downbeats.len()), "wanted {what} at {} struck on all {} downbeats of ten minutes, got {} and {}", pace.named(), downbeats.len(), leader.len(), follower.len());
    let shown = &parted[..parted.len().min(SHOWN)];
    let minute = parted.first().map_or(0.0, |&(_, frame, _, _)| pace.minute(frame));
    assert!(parted.is_empty(), "wanted {what} at {} struck on the grid frame of every downbeat together for ten minutes, the last at frame {} struck at {:?} and {:?}; {} of {} downbeats apart, the first as (bar, grid frame, struck, struck) {shown:?} from minute {minute:.2}", pace.named(), mark.0, mark.1, mark.2, parted.len(), downbeats.len());
}

fn export_song(pace: Pace) -> Project {
    song(pace, vec![notes(pace, &AROUND_THE_BURST), bursts(pace, BURST_BEAT)], false)
}

fn exported(project: &Project, waves: &[Arc<Wave>], pace: Pace) -> Vec<u8> {
    let bytes = support::bounce(project, waves, (0, pace.beats() as i32 * TICKS_PER_BEAT), Tail::Cut).expect("wanted the ten minute song to export");
    let frames = pace.frame(pace.beats());
    assert_eq!((bytes.len() - HEADER) / BYTES_PER_FRAME, frames, "wanted the export of {} beats at {} exactly {frames} frames long", pace.beats(), pace.named());
    bytes
}

fn steps(frame: &[u8; BYTES_PER_FRAME]) -> [i32; 2] {
    [0, 3].map(|at| i32::from_le_bytes([0, frame[at], frame[at + 1], frame[at + 2]]) >> 8)
}

fn sample(frame: &[u8; BYTES_PER_FRAME]) -> f32 {
    steps(frame)[0] as f32 / SCALE
}

#[test]
fn the_metronome_holds_the_grid_for_ten_minutes_at_128_bpm_and_44_1_khz() {
    let onsets = Player::playing(&metronome(CD_128), CD_128, &[]).even(CD_128.heard());
    on_grid(&onsets, &CD_128.every(1), CD_128, "the metronome's clicks");
}

#[test]
fn the_metronome_holds_the_grid_for_ten_minutes_at_174_bpm_and_48_khz() {
    let onsets = Player::playing(&metronome(STUDIO_174), STUDIO_174, &[]).even(STUDIO_174.heard());
    on_grid(&onsets, &STUDIO_174.every(1), STUDIO_174, "the metronome's clicks");
}

#[test]
fn the_metronome_holds_the_grid_for_ten_minutes_at_137_3_bpm_and_96_khz() {
    let onsets = Player::playing(&metronome(HIGH_137), HIGH_137, &[]).even(HIGH_137.heard());
    on_grid(&onsets, &HIGH_137.every(1), HIGH_137, "the metronome's clicks");
}

#[test]
fn the_metronome_strikes_its_last_minute_exactly_as_its_first() {
    for pace in TIE_FREE {
        let onsets = Player::playing(&metronome(pace), pace, &[]).even(pace.heard());
        in_step(&onsets, &pace.every(1), pace, "the metronome's clicks");
    }
}

#[test]
fn core_notes_on_every_beat_hold_the_grid_for_ten_minutes_at_174_bpm_and_48_khz() {
    let onsets = Player::playing(&song(STUDIO_174, vec![notes(STUDIO_174, &EVERY_BEAT)], false), STUDIO_174, &[]).even(STUDIO_174.heard());
    in_step(&onsets, &STUDIO_174.every(1), STUDIO_174, "a Core note on every beat");
}

#[test]
fn core_notes_on_every_beat_hold_the_grid_for_ten_minutes_at_137_3_bpm_and_96_khz() {
    let onsets = Player::playing(&song(HIGH_137, vec![notes(HIGH_137, &EVERY_BEAT)], false), HIGH_137, &[]).even(HIGH_137.heard());
    in_step(&onsets, &HIGH_137.every(1), HIGH_137, "a Core note on every beat");
}

#[test]
fn core_notes_on_every_bar_hold_the_grid_for_ten_minutes_at_128_bpm_and_44_1_khz() {
    let onsets = Player::playing(&song(CD_128, vec![notes(CD_128, &DOWNBEAT)], false), CD_128, &[]).even(CD_128.heard());
    on_grid(&onsets, &CD_128.every(BAR), CD_128, "a Core note on every bar");
}

#[test]
fn a_held_quarter_arp_holds_the_grid_for_ten_minutes_at_128_bpm_and_44_1_khz() {
    let onsets = Player::arpeggiating(CD_128).even(CD_128.heard());
    on_grid(&onsets, &CD_128.every(1), CD_128, "a held quarter note arp's steps");
}

#[test]
fn a_held_quarter_arp_holds_the_grid_for_ten_minutes_at_137_3_bpm_and_96_khz() {
    let onsets = Player::arpeggiating(HIGH_137).even(HIGH_137.heard());
    in_step(&onsets, &HIGH_137.every(1), HIGH_137, "a held quarter note arp's steps");
}

#[test]
fn a_44_1_khz_burst_on_every_bar_holds_the_grid_for_ten_minutes_at_174_bpm_and_48_khz() {
    let onsets = Player::playing(&song(STUDIO_174, vec![bursts(STUDIO_174, 0)], false), STUDIO_174, &[burst(CD_RATE)]).even(STUDIO_174.heard());
    on_grid(&onsets, &STUDIO_174.every(BAR), STUDIO_174, "a 44.1 kHz burst clip on every bar");
}

#[test]
fn a_48_khz_burst_on_every_bar_holds_the_grid_for_ten_minutes_at_137_3_bpm_and_96_khz() {
    let onsets = Player::playing(&song(HIGH_137, vec![bursts(HIGH_137, 0)], false), HIGH_137, &[burst(STUDIO_RATE)]).even(HIGH_137.heard());
    on_grid(&onsets, &HIGH_137.every(BAR), HIGH_137, "a 48 kHz burst clip on every bar");
}

#[test]
fn the_metronome_and_core_notes_strike_the_same_frame_in_the_mix_for_ten_minutes() {
    let [clicks, notes, _] = mixed(STUDIO_174);
    let downbeats: Vec<usize> = strikes(&clicks).into_iter().step_by(BAR).collect();
    same_frames(STUDIO_174, "the metronome and a Core note on every downbeat, played together", &downbeats, &strikes(&notes));
}

#[test]
fn a_burst_clip_strikes_the_same_frame_as_the_metronome_and_core_notes_in_the_mix_for_ten_minutes() {
    let [clicks, _, bursts] = mixed(STUDIO_174);
    let downbeats: Vec<usize> = strikes(&clicks).into_iter().step_by(BAR).collect();
    same_frames(STUDIO_174, "the metronome and a 44.1 kHz burst clip on every downbeat, played together with Core notes", &downbeats, &strikes(&bursts));
}

#[test]
fn the_metronome_strikes_every_pass_of_a_four_bar_loop_on_the_same_frames_for_ten_minutes() {
    looped(&metronome(STUDIO_174), STUDIO_174, "the metronome in a loop over beats 8 to 24");
}

#[test]
fn core_notes_strike_every_pass_of_a_four_bar_loop_on_the_same_frames_for_ten_minutes() {
    looped(&song(STUDIO_174, vec![notes(STUDIO_174, &EVERY_BEAT)], false), STUDIO_174, "a Core note on every beat in a loop over beats 8 to 24");
}

#[test]
fn ragged_blocks_strike_the_metronome_on_the_same_frames_as_even_blocks_for_ten_minutes() {
    let parted: Vec<String> = PACES
        .iter()
        .filter_map(|&pace| {
            let ragged = Player::playing(&metronome(pace), pace, &[]).ragged(pace.heard());
            let even = Player::playing(&metronome(pace), pace, &[]).even(pace.heard());
            on_grid(&ragged, &pace.every(1), pace, "the metronome's clicks in ragged blocks");
            alike(&ragged, &even, pace)
        })
        .collect();
    same_in_any_blocks(parted, "the metronome's clicks");
}

#[test]
fn ragged_blocks_strike_core_notes_on_the_same_frames_as_even_blocks_for_ten_minutes() {
    let project = song(CD_128, vec![notes(CD_128, &EVERY_BEAT)], false);
    let ragged = Player::playing(&project, CD_128, &[]).ragged(CD_128.heard());
    let even = Player::playing(&project, CD_128, &[]).even(CD_128.heard());
    on_grid(&ragged, &CD_128.every(1), CD_128, "a Core note on every beat in ragged blocks");
    same_in_any_blocks(alike(&ragged, &even, CD_128), "a Core note on every beat");
}

#[test]
fn ragged_blocks_strike_the_arp_on_the_same_frames_as_even_blocks_for_ten_minutes() {
    let ragged = Player::arpeggiating(HIGH_137).ragged(HIGH_137.heard());
    let even = Player::arpeggiating(HIGH_137).even(HIGH_137.heard());
    on_grid(&ragged, &HIGH_137.every(1), HIGH_137, "a held quarter note arp's steps in ragged blocks");
    same_in_any_blocks(alike(&ragged, &even, HIGH_137), "a held quarter note arp's steps");
}

#[test]
fn ragged_blocks_strike_burst_clips_on_the_same_frames_as_even_blocks_for_ten_minutes() {
    let (project, waves) = (song(STUDIO_174, vec![bursts(STUDIO_174, 0)], false), [burst(CD_RATE)]);
    let ragged = Player::playing(&project, STUDIO_174, &waves).ragged(STUDIO_174.heard());
    let even = Player::playing(&project, STUDIO_174, &waves).even(STUDIO_174.heard());
    on_grid(&ragged, &STUDIO_174.every(BAR), STUDIO_174, "a 44.1 kHz burst clip on every bar in ragged blocks");
    same_in_any_blocks(alike(&ragged, &even, STUDIO_174), "a 44.1 kHz burst clip on every bar");
}

#[test]
fn clicks_are_only_ever_a_rounded_beat_apart_for_ten_minutes() {
    for pace in PACES {
        let onsets = Player::playing(&metronome(pace), pace, &[]).even(pace.heard());
        steady(&onsets, 1, pace.beats() + 1, pace, "the metronome's clicks");
    }
}

#[test]
fn core_notes_are_only_ever_a_rounded_beat_apart_for_ten_minutes() {
    for pace in PACES {
        let onsets = Player::playing(&song(pace, vec![notes(pace, &EVERY_BEAT)], false), pace, &[]).even(pace.heard());
        steady(&onsets, 1, pace.beats() + 1, pace, "a Core note on every beat");
    }
}

#[test]
fn arp_steps_are_only_ever_a_rounded_beat_apart_for_ten_minutes() {
    for pace in PACES {
        let onsets = Player::arpeggiating(pace).even(pace.heard());
        steady(&onsets, 1, pace.beats() + 1, pace, "a held quarter note arp's steps");
    }
}

#[test]
fn burst_clips_are_only_ever_a_rounded_bar_apart_for_ten_minutes() {
    for pace in PACES {
        let onsets = Player::playing(&song(pace, vec![bursts(pace, 0)], false), pace, &[burst(CD_RATE)]).even(pace.heard());
        steady(&onsets, BAR, pace.beats() / BAR + 1, pace, "a 44.1 kHz burst clip on every bar");
    }
}

#[test]
fn a_ten_minute_export_lands_every_note_and_burst_on_the_grid() {
    let (project, waves) = (export_song(STUDIO_174), [burst(CD_RATE)]);
    let bytes = exported(&project, &waves, STUDIO_174);
    let mut onsets = Onsets::default();
    for frames in bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.chunks(BLOCK) {
        onsets.feed(&frames.iter().map(sample).collect::<Vec<f32>>());
    }
    let wanted: Vec<(usize, usize)> = (0..STUDIO_174.beats()).map(|beat| (beat, STUDIO_174.frame(beat))).collect();
    on_grid(&onsets.at, &wanted, STUDIO_174, "the exported Core notes on beats 1, 2 and 4 and the 44.1 kHz burst on beat 3 of every bar");
}

#[test]
fn a_ten_minute_export_matches_live_playback_sample_for_sample() {
    let (project, waves) = (export_song(STUDIO_174), [burst(CD_RATE)]);
    let bytes = exported(&project, &waves, STUDIO_174);
    let file = bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
    let mut player = Player::playing(&project, STUDIO_174, &waves);
    let (mut done, mut parted, mut worst, mut shown) = (0, 0, (0, 0, 0.0, 0.0), Vec::new());
    while done < file.len() {
        let n = BLOCK.min(file.len() - done);
        let (left, right) = player.render(n);
        let mut live = Wav::new(n);
        live.append(left, right);
        let live = live.finish();
        for (index, (live, exported)) in live[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.iter().zip(&file[done..]).enumerate().filter(|(_, (live, exported))| live != exported) {
            parted += 1;
            let apart = steps(live).iter().zip(steps(exported)).map(|(a, b)| a.abs_diff(b)).fold(0, u32::max);
            if apart > worst.0 {
                worst = (apart, done + index, sample(live), sample(exported));
            }
            if shown.len() < SHOWN {
                shown.push((done + index, sample(live), sample(exported)));
            }
        }
        done += n;
    }
    let minute = shown.first().map_or(0.0, |&(frame, _, _)| STUDIO_174.minute(frame));
    let (most, at, live, exported) = worst;
    assert!(parted == 0, "wanted the ten minute export at {} to match live playback written the same way, sample for sample; {parted} of {} frames apart, the first as (frame, live, exported) {shown:?} from minute {minute:.4}, the worst {most} steps of the 24-bit file at frame {at}, minute {:.4}, {live} live and {exported} exported", STUDIO_174.named(), file.len(), STUDIO_174.minute(at));
}
