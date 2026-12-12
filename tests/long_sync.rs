use bp::arp::{Arp, Articulation, Lane, Pattern};
use bp::audio::{Audio, Renderer, Tail};
use bp::core::Params;
use bp::core::params::Modulation;
use bp::division::Division;
use bp::project::{BEATS_PER_BAR, Clip, Note, Project, Row, TICKS_PER_BAR, TICKS_PER_BEAT, Track, VELOCITY};
use bp::wav::{Wav, Wave};
use std::sync::Arc;
use support::{BLOCK, Onsets, WITHIN, core_layer, midi};

const MINUTES: f64 = 5.0;
const SECONDS_PER_MINUTE: f64 = 60.0;
const CD_RATE: f64 = 44_100.0;
const STUDIO_RATE: f64 = 48_000.0;
const HIGH_RATE: f64 = 96_000.0;
const CD_128: Pace = Pace { bpm: 128.0, rate: CD_RATE, wave_rate: CD_RATE };
const STUDIO_174: Pace = Pace { bpm: 174.0, rate: STUDIO_RATE, wave_rate: CD_RATE };
const HIGH_137: Pace = Pace { bpm: 137.3, rate: HIGH_RATE, wave_rate: STUDIO_RATE };
const BAR: i32 = BEATS_PER_BAR;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const KEY: u8 = 60;
const NOTE_BEATS: f32 = 0.25;
const ENVELOPE_MS: f64 = 1.0;
const CORE_LEVEL: f64 = 0.25;
const HARD_LEFT: f64 = -1.0;
const WHOLE_MOD: i8 = 100;
const BURST: &str = "burst";
const BURST_LEVEL: i16 = 8_192;
const BURST_SECONDS: f64 = 0.01;
const LOOP: (usize, usize) = (8, 24);
const SUMMED: f32 = 1e-6;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;

#[derive(Clone, Copy)]
struct Pace {
    bpm: f64,
    rate: f64,
    wave_rate: f64,
}

impl Pace {
    fn frame(self, beat: usize) -> usize {
        (beat as f64 * self.rate * SECONDS_PER_MINUTE / self.bpm).round() as usize
    }

    fn beats(self) -> usize {
        (MINUTES * self.bpm).floor() as usize
    }

    fn half_a_beat(self) -> usize {
        self.frame(1) / 2
    }

    fn minute(self, frame: usize) -> f64 {
        frame as f64 / self.rate / SECONDS_PER_MINUTE
    }

    fn every_beat(self) -> Vec<usize> {
        (0..=self.beats()).map(|beat| self.frame(beat)).collect()
    }

    fn every_pass(self) -> Vec<usize> {
        let (start, end) = LOOP;
        let (first, pass) = (self.frame(end), self.pass());
        let opening = (0..end).map(|beat| self.frame(beat));
        let laps = (0..).flat_map(|lap| (start..end).map(move |beat| first + lap * pass + self.frame(beat) - self.frame(start)));
        opening.chain(laps).take_while(|&frame| frame <= self.frame(self.beats())).collect()
    }

    fn pass(self) -> usize {
        self.frame(LOOP.1) - self.frame(LOOP.0)
    }

    fn wraps(self, rendered: usize) -> u16 {
        (0..).take_while(|lap| self.frame(LOOP.1) + lap * self.pass() <= rendered).count() as u16
    }

    fn named(self) -> String {
        format!("{} bpm at {} Hz", self.bpm, self.rate)
    }
}

#[derive(Clone, Copy)]
enum ArpGrid {
    Key,
    Song,
}

struct Pair {
    pace: Pace,
    project: Project,
    centred: &'static str,
    leftward: &'static str,
}

impl Pair {
    fn clicks_and_arp(pace: Pace, grid: ArpGrid) -> Pair {
        let leftward = match grid {
            ArpGrid::Key => "the steps of a held quarter note arp retriggered by its key",
            ArpGrid::Song => "the steps of a held quarter note arp locked to the song's grid",
        };
        Pair { pace, project: song(pace, vec![arp(grid)], true), centred: "the metronome's clicks", leftward }
    }

    fn bursts_and_notes(pace: Pace) -> Pair {
        Pair { pace, project: song(pace, vec![notes(pace), bursts(pace)], false), centred: "a burst clip on every beat", leftward: "a Core note on every beat" }
    }

    fn held(&self, player: &mut Player, wanted: &[usize], sizes: impl Iterator<Item = usize>, how: &str) -> usize {
        let frames = wanted.last().map_or(0, |last| last + self.pace.half_a_beat());
        let (mut sizes, mut heard) = (sizes, Heard::default());
        while heard.frames() < frames {
            let n = sizes.next().unwrap_or(BLOCK).min(frames - heard.frames());
            let (left, right) = player.render(n);
            heard.feed(left, right);
        }
        self.strikes(&heard, wanted, how);
        frames
    }

    fn strikes(&self, heard: &Heard, wanted: &[usize], how: &str) {
        in_step(&heard.centred.at, wanted, self.pace, &format!("{} {how}", self.centred));
        in_step(&heard.leftward.at, wanted, self.pace, &format!("{} {how}", self.leftward));
    }

    fn holds_the_grid(&self) {
        self.held(&mut Player::playing(&self.project, self.pace), &self.pace.every_beat(), std::iter::repeat(BLOCK), "in even blocks");
    }

    fn holds_the_grid_in_ragged_blocks(&self) {
        self.held(&mut Player::playing(&self.project, self.pace), &self.pace.every_beat(), RAGGED.into_iter().cycle(), &format!("in blocks of {RAGGED:?}"));
    }

    fn holds_the_grid_through_a_loop(&self) {
        let (start, end) = LOOP;
        let mut player = Player::looping(&self.project, self.pace);
        let rendered = self.held(&mut player, &self.pace.every_pass(), std::iter::repeat(BLOCK), &format!("in a loop over beats {start} to {end}"));
        let (heard, counted) = (player.audio.position().wraps, self.pace.wraps(rendered));
        assert_eq!(heard, counted, "wanted the loop over beats {start} to {end} at {} to wrap {counted} times in {MINUTES} minutes, every pass {} frames, it wrapped {heard} times", self.pace.named(), self.pace.pass());
    }
}

#[derive(Default)]
struct Heard {
    centred: Onsets,
    leftward: Onsets,
}

impl Heard {
    fn frames(&self) -> usize {
        self.centred.frame
    }

    fn feed(&mut self, left: &[f32], right: &[f32]) {
        let mut beside = [0.0; MAX_FRAMES];
        for (beside, (left, right)) in beside.iter_mut().zip(left.iter().zip(right)) {
            *beside = left - right;
        }
        self.centred.feed(right);
        self.leftward.feed(&beside[..left.len()]);
    }
}

struct Player {
    audio: Audio,
    renderer: Renderer,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Player {
    fn new(project: &Project, pace: Pace) -> Player {
        let (mut audio, mut renderer) = Audio::open(pace.rate, MAX_FRAMES, support::inline());
        renderer.patient();
        audio.sync(project, None, &[], &[burst(pace)]);
        if arps(&project.tracks[0]) {
            audio.note_on(0, KEY, VELOCITY);
        }
        Player { audio, renderer, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES] }
    }

    fn playing(project: &Project, pace: Pace) -> Player {
        let mut player = Player::new(project, pace);
        player.audio.play(0.0);
        player
    }

    fn looping(project: &Project, pace: Pace) -> Player {
        let mut player = Player::new(project, pace);
        player.audio.set_loop(Some((LOOP.0 as f64, LOOP.1 as f64)));
        player.audio.play(0.0);
        player
    }

    fn render(&mut self, n: usize) -> (&[f32], &[f32]) {
        self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
        (&self.left[..n], &self.right[..n])
    }
}

fn struck_hard_left() -> Row {
    let mut patch = Params::DEFAULT;
    patch.amp.attack_ms = ENVELOPE_MS;
    patch.amp.release_ms = ENVELOPE_MS;
    patch.modulation = Modulation { pan: HARD_LEFT, sampled: true, sample: 1.0, ..Modulation::DEFAULT };
    Row::Core(core_layer(CORE_LEVEL, patch))
}

fn arp(grid: ArpGrid) -> Track {
    let mut pattern = Pattern::DEFAULT;
    (0..pattern.length()).for_each(|step| pattern.set(Lane::Mod, step, WHOLE_MOD));
    let arp = Arp { on: true, rate: Division::Quarter, gate: Arp::MIN_GATE, retrigger: matches!(grid, ArpGrid::Key), pattern, ..Arp::DEFAULT };
    Track { rack: vec![midi(arp), struck_hard_left()], ..Track::blank() }
}

fn arps(track: &Track) -> bool {
    matches!(track.rack.first(), Some(Row::Midi(row)) if row.arp.on)
}

fn notes(pace: Pace) -> Track {
    let note = |beat: i32| Note { pitch: KEY, start: beat as f32, length: NOTE_BEATS, velocity: VELOCITY, articulation: Articulation::PLAIN };
    let clip = |bar: i32| Clip { start: bar * TICKS_PER_BAR, length: TICKS_PER_BAR, label: String::new(), notes: (0..BAR).map(note).collect(), file: None };
    Track { rack: vec![midi(Arp::DEFAULT), struck_hard_left()], clips: (0..=pace.beats() as i32 / BAR).map(clip).collect(), ..Track::blank() }
}

fn bursts(pace: Pace) -> Track {
    let clip = |beat: i32| Clip::audio(beat * TICKS_PER_BEAT, TICKS_PER_BEAT, String::from(BURST), String::from(BURST));
    Track { clips: (0..=pace.beats() as i32).map(clip).collect(), ..Track::audio() }
}

fn burst(pace: Pace) -> Arc<Wave> {
    Arc::new(Wave::sound(String::from(BURST), pace.wave_rate, 1, vec![BURST_LEVEL; (BURST_SECONDS * pace.wave_rate) as usize]))
}

fn song(pace: Pace, tracks: Vec<Track>, metronome: bool) -> Project {
    let mut project = Project::new();
    project.bpm = pace.bpm;
    project.metronome = metronome;
    project.tracks = tracks;
    project
}

fn in_step(onsets: &[usize], wanted: &[usize], pace: Pace, what: &str) {
    let rise = onsets.first().zip(wanted.first()).map_or(usize::MAX, |(at, frame)| at.wrapping_sub(*frame));
    assert!(rise <= WITHIN, "wanted {what} at {} first heard within {WITHIN} of frame {:?}, heard it first at {:?}", pace.named(), wanted.first(), onsets.first());
    if let Some((strike, (frame, at))) = wanted.iter().zip(onsets).enumerate().find(|(_, (frame, at))| **at != **frame + rise) {
        panic!("wanted {what} at {} every strike exactly {rise} after its grid frame, round(beat × {} × 60 / {}), as the first is, for {MINUTES} minutes; strike {strike} at minute {:.2} wanted frame {}, got frame {at}", pace.named(), pace.rate, pace.bpm, pace.minute(*frame), frame + rise);
    }
    assert_eq!(onsets.len(), wanted.len(), "wanted {what} at {} heard {} times in {MINUTES} minutes, heard {} times", pace.named(), wanted.len(), onsets.len());
}

#[test]
fn the_metronome_and_a_held_arp_strike_every_beat_of_five_minutes_on_its_frame_at_128_bpm_and_44_1_khz() {
    Pair::clicks_and_arp(CD_128, ArpGrid::Key).holds_the_grid();
}

#[test]
fn the_metronome_and_a_held_arp_strike_every_beat_of_five_minutes_on_its_frame_at_137_3_bpm_and_96_khz() {
    Pair::clicks_and_arp(HIGH_137, ArpGrid::Key).holds_the_grid();
}

#[test]
fn core_notes_and_44_1_khz_burst_clips_strike_every_beat_of_five_minutes_on_its_frame_at_128_bpm_and_44_1_khz() {
    Pair::bursts_and_notes(CD_128).holds_the_grid();
}

#[test]
fn core_notes_and_48_khz_burst_clips_strike_every_beat_of_five_minutes_on_its_frame_at_137_3_bpm_and_96_khz() {
    Pair::bursts_and_notes(HIGH_137).holds_the_grid();
}

#[test]
fn the_metronome_an_arp_core_notes_and_burst_clips_strike_the_same_frames_in_the_mix_for_five_minutes_at_174_bpm_and_48_khz() {
    let pace = STUDIO_174;
    let pairs = [Pair::clicks_and_arp(pace, ArpGrid::Key), Pair::bursts_and_notes(pace)];
    let mut mix = Player::playing(&song(pace, vec![arp(ArpGrid::Key), notes(pace), bursts(pace)], true), pace);
    let mut parts = pairs.each_ref().map(|pair| Player::playing(&pair.project, pace));
    let mut heard: [Heard; 2] = std::array::from_fn(|_| Heard::default());
    let (wanted, mut done) = (pace.every_beat(), 0);
    let frames = pace.frame(pace.beats()) + pace.half_a_beat();
    while done < frames {
        let n = BLOCK.min(frames - done);
        let (left, right) = mix.render(n);
        let mut rest = [left.to_vec(), right.to_vec()];
        for (part, heard) in parts.iter_mut().zip(&mut heard) {
            let (left, right) = part.render(n);
            heard.feed(left, right);
            for (rest, part) in rest.iter_mut().zip([left, right]) {
                rest.iter_mut().zip(part).for_each(|(rest, part)| *rest -= part);
            }
        }
        if let Some(at) = (0..n).find(|&at| rest.iter().any(|side| side[at].abs() > SUMMED)) {
            panic!("wanted the metronome, an arp, notes and bursts played together at {} to sum to each pair played alone within {SUMMED} for {MINUTES} minutes, got {} left and {} right apart at frame {}, minute {:.2}", pace.named(), rest[0][at], rest[1][at], done + at, pace.minute(done + at));
        }
        done += n;
    }
    for (pair, heard) in pairs.iter().zip(&heard) {
        pair.strikes(heard, &wanted, "beside the mix");
    }
}

#[test]
fn the_metronome_and_an_arp_strike_every_pass_of_a_four_bar_loop_on_the_same_frames_for_five_minutes() {
    Pair::clicks_and_arp(STUDIO_174, ArpGrid::Song).holds_the_grid_through_a_loop();
}

#[test]
fn core_notes_and_burst_clips_strike_every_pass_of_a_four_bar_loop_on_the_same_frames_for_five_minutes() {
    Pair::bursts_and_notes(STUDIO_174).holds_the_grid_through_a_loop();
}

#[test]
fn ragged_blocks_strike_the_metronome_and_an_arp_on_every_beats_frame_for_five_minutes_at_128_bpm_and_44_1_khz() {
    Pair::clicks_and_arp(CD_128, ArpGrid::Song).holds_the_grid_in_ragged_blocks();
}

#[test]
fn ragged_blocks_strike_the_metronome_and_a_held_arp_on_every_beats_frame_for_five_minutes_at_137_3_bpm_and_96_khz() {
    Pair::clicks_and_arp(HIGH_137, ArpGrid::Key).holds_the_grid_in_ragged_blocks();
}

#[test]
fn ragged_blocks_strike_core_notes_and_burst_clips_on_every_beats_frame_for_five_minutes_at_128_bpm_and_44_1_khz() {
    Pair::bursts_and_notes(CD_128).holds_the_grid_in_ragged_blocks();
}

#[test]
fn ragged_blocks_strike_core_notes_and_burst_clips_on_every_beats_frame_for_five_minutes_at_174_bpm_and_48_khz() {
    Pair::bursts_and_notes(STUDIO_174).holds_the_grid_in_ragged_blocks();
}

#[test]
fn a_five_minute_export_matches_live_playback_sample_for_sample_with_every_note_and_burst_on_its_frame() {
    let pace = STUDIO_174;
    let pair = Pair::bursts_and_notes(pace);
    let bytes = support::bounce(&pair.project, &[burst(pace)], (0, pace.beats() as i32 * TICKS_PER_BEAT), Tail::Cut).expect("wanted the five minute song to export");
    let file = bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
    assert_eq!(file.len(), pace.frame(pace.beats()), "wanted the export of {} beats at {} exactly {} frames long, got {}", pace.beats(), pace.named(), pace.frame(pace.beats()), file.len());
    let (mut player, mut heard) = (Player::playing(&pair.project, pace), Heard::default());
    for (block, exported) in file.chunks(BLOCK).enumerate() {
        let (left, right) = player.render(exported.len());
        heard.feed(left, right);
        let mut live = Wav::new(exported.len());
        live.append(left, right);
        let live = live.finish();
        let live = live[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
        if let Some(at) = live.iter().zip(exported).position(|(live, exported)| live != exported) {
            let frame = block * BLOCK + at;
            panic!("wanted the five minute export at {} to match live playback written the same way, sample for sample; first apart at frame {frame}, minute {:.4}, {} left and {} right live, written as {:?}, exported as {:?}", pace.named(), pace.minute(frame), left[at], right[at], live[at], exported[at]);
        }
    }
    pair.strikes(&heard, &pace.every_beat()[..pace.beats()], "live, as exported");
}
