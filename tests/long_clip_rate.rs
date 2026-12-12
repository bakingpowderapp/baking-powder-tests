use bp::audio::{Audio, Tail};
use bp::project::{Clip, Project, TICKS_PER_BEAT, Track};
use bp::wav::{Wav, Wave};
use std::sync::{Arc, OnceLock};
use support::{BLOCK, GAP, WITHIN, channels_apart};

const SECONDS_PER_MINUTE: f64 = 60.0;
const CD_RATE: f64 = 44_100.0;
const STUDIO_RATE: f64 = 48_000.0;
const HIGH_RATE: f64 = 96_000.0;
const STUDIO_BPM: f64 = 174.0;
const HIGH_BPM: f64 = 137.3;
const SLOW_BPM: f64 = 120.0;
const CD_AT_STUDIO: Pair = Pair { wave: CD_RATE, rate: STUDIO_RATE, bpm: STUDIO_BPM, minutes: 5 };
const STUDIO_AT_CD: Pair = Pair { wave: STUDIO_RATE, rate: CD_RATE, bpm: STUDIO_BPM, minutes: 5 };
const CD_AT_HIGH: Pair = Pair { wave: CD_RATE, rate: HIGH_RATE, bpm: HIGH_BPM, minutes: 2 };
const HIGH_AT_HIGH: Pair = Pair { wave: HIGH_RATE, rate: HIGH_RATE, bpm: STUDIO_BPM, minutes: 4 };
const LAST_WHOLE_F32_FRAME: usize = 1 << f32::MANTISSA_DIGITS;
const OPENING_BEATS: usize = STUDIO_BPM as usize;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const EVEN: [usize; 1] = [BLOCK];
const CLICKS: &str = "clicks";
const CLICK_LEVEL: i16 = 16_384;
const HEARD: f32 = 1e-3;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SHOWN: usize = 4;

fn at(beat: usize, rate: f64, bpm: f64) -> usize {
    (beat as f64 * rate * SECONDS_PER_MINUTE / bpm).round() as usize
}

#[derive(Clone, Copy)]
struct Pair {
    wave: f64,
    rate: f64,
    bpm: f64,
    minutes: usize,
}

impl Pair {
    fn beats(self) -> usize {
        (self.minutes as f64 * self.bpm).floor() as usize
    }

    fn grid(self, beat: usize) -> usize {
        at(beat, self.rate, self.bpm)
    }

    fn sample(self, beat: usize) -> usize {
        at(beat, self.wave, self.bpm)
    }

    fn lands(self, beat: usize) -> usize {
        (self.sample(beat) as f64 * self.rate / self.wave).round() as usize
    }

    fn slack(self) -> usize {
        WITHIN + (self.rate / (2.0 * self.wave)).floor() as usize
    }

    fn half_a_beat_past(self, beat: usize) -> usize {
        ((beat as f64 + 0.5) * self.rate * SECONDS_PER_MINUTE / self.bpm).round() as usize
    }

    fn heard(self) -> usize {
        self.half_a_beat_past(self.beats())
    }

    fn minute(self, frame: usize) -> usize {
        ((frame as f64 / self.rate / SECONDS_PER_MINUTE) as usize).min(self.minutes - 1)
    }

    fn named(self) -> String {
        format!("a {} minute {} kHz wave of clicks at {} bpm played at {} kHz", self.minutes, self.wave / 1_000.0, self.bpm, self.rate / 1_000.0)
    }

    fn wave_of_clicks(self) -> Arc<Wave> {
        let mut pcm = vec![0i16; self.sample(self.beats() + 1)];
        for beat in 0..=self.beats() {
            pcm[self.sample(beat)] = CLICK_LEVEL;
        }
        Arc::new(Wave::sound(String::from(CLICKS), self.wave, 1, pcm))
    }

    fn song(self, bpm: f64) -> Project {
        let seconds = self.sample(self.beats() + 1) as f64 / self.wave;
        let beats = (seconds * bpm / SECONDS_PER_MINUTE).ceil() as i32 + 1;
        let mut project = Project::new();
        project.bpm = bpm;
        project.tracks = vec![Track { clips: vec![Clip::audio(0, beats * TICKS_PER_BEAT, String::from(CLICKS), String::from(CLICKS))], ..Track::audio() }];
        project
    }

    fn clicks(self) -> Vec<usize> {
        let mut peaks = Peaks::new();
        play(&self.song(self.bpm), self.rate, &self.wave_of_clicks(), self.heard(), &EVEN, |left, _| peaks.feed(left));
        peaks.at
    }
}

struct Peaks {
    frame: usize,
    quiet: usize,
    loudest: f32,
    at: Vec<usize>,
}

impl Peaks {
    fn new() -> Peaks {
        Peaks { frame: 0, quiet: GAP, loudest: 0.0, at: Vec::new() }
    }

    fn feed(&mut self, samples: &[f32]) {
        for &sample in samples {
            let level = sample.abs();
            if level < HEARD {
                self.quiet += 1;
            } else {
                if self.quiet >= GAP {
                    self.at.push(self.frame);
                    self.loudest = level;
                } else if level > self.loudest
                    && let Some(last) = self.at.last_mut()
                {
                    *last = self.frame;
                    self.loudest = level;
                }
                self.quiet = 0;
            }
            self.frame += 1;
        }
    }
}

struct Opening {
    frames: usize,
    channels: [Vec<f32>; 2],
}

impl Opening {
    fn new() -> Opening {
        let frames = CD_AT_STUDIO.half_a_beat_past(OPENING_BEATS);
        Opening { frames, channels: [Vec::with_capacity(frames), Vec::with_capacity(frames)] }
    }

    fn feed(&mut self, left: &[f32], right: &[f32]) {
        let wanted = left.len().min(self.frames - self.channels[0].len());
        self.channels[0].extend_from_slice(&left[..wanted]);
        self.channels[1].extend_from_slice(&right[..wanted]);
    }

    fn played(bpm: f64) -> Opening {
        let mut opening = Opening::new();
        play(&CD_AT_STUDIO.song(bpm), CD_AT_STUDIO.rate, &cd_clicks(), opening.frames, &EVEN, |left, right| opening.feed(left, right));
        opening
    }

    fn even() -> &'static Opening {
        static PLAYED: OnceLock<Opening> = OnceLock::new();
        PLAYED.get_or_init(|| Opening::played(CD_AT_STUDIO.bpm))
    }
}

fn cd_clicks() -> Arc<Wave> {
    static WAVE: OnceLock<Arc<Wave>> = OnceLock::new();
    Arc::clone(WAVE.get_or_init(|| CD_AT_STUDIO.wave_of_clicks()))
}

fn play(project: &Project, rate: f64, wave: &Arc<Wave>, frames: usize, sizes: &[usize], mut hear: impl FnMut(&[f32], &[f32])) {
    let (mut audio, mut renderer) = Audio::open(rate, MAX_FRAMES, support::inline());
    renderer.patient();
    audio.sync(project, None, &[], std::slice::from_ref(wave));
    audio.play(0.0);
    let (mut left, mut right) = (vec![0.0; MAX_FRAMES], vec![0.0; MAX_FRAMES]);
    let mut done = 0;
    for &size in sizes.iter().cycle() {
        let n = size.min(frames - done);
        renderer.render(&mut left[..n], &mut right[..n]);
        hear(&left[..n], &right[..n]);
        done += n;
        if done == frames {
            return;
        }
    }
}

fn holds(clicks: &[usize], pair: Pair, what: &str) {
    let count = pair.beats() + 1;
    let rows: Vec<(usize, i64, i64)> = clicks.iter().enumerate().map(|(beat, &frame)| (beat, frame as i64 - pair.grid(beat) as i64, frame as i64 - pair.lands(beat) as i64)).collect();
    let mut minutes = vec![(0i64, 0i64); pair.minutes];
    for &(beat, grid, own) in &rows {
        let minute = &mut minutes[pair.minute(pair.grid(beat))];
        minute.0 = if grid.abs() > minute.0.abs() { grid } else { minute.0 };
        minute.1 = if own.abs() > minute.1.abs() { own } else { minute.1 };
    }
    assert_eq!(clicks.len(), count, "wanted {what}, {}, heard once on each of {count} beats, heard {} clicks", pair.named(), clicks.len());
    let strayed: Vec<(usize, usize, usize)> = rows.iter().filter(|row| row.2.unsigned_abs() as usize > WITHIN).map(|row| (row.0, pair.lands(row.0), clicks[row.0])).collect();
    let minute = strayed.first().map_or(0, |&(_, frame, _)| pair.minute(frame) + 1);
    assert!(
        strayed.is_empty(),
        "wanted every click of {what}, {}, within {WITHIN} of the frame its own sample lands on, round(round(beat × {} × 60 / {}) × {} / {}), as a clip played at its own speed from beat 0; {} beyond it, the first as (beat, wanted frame, heard frame) {:?} in minute {minute}",
        pair.named(),
        pair.wave,
        pair.bpm,
        pair.rate,
        pair.wave,
        strayed.len(),
        &strayed[..strayed.len().min(SHOWN)]
    );
    let off: Vec<(usize, usize, usize)> = rows.iter().filter(|row| row.1.unsigned_abs() as usize > pair.slack()).map(|row| (row.0, pair.grid(row.0), clicks[row.0])).collect();
    assert!(off.is_empty(), "wanted every click of {what}, {}, within {} of the playback grid, round(beat × {} × 60 / {}): {WITHIN} and the {} whole frames half a {} Hz sample spans at {} Hz; {} beyond it, the first as (beat, grid frame, heard frame) {:?}", pair.named(), pair.slack(), pair.rate, pair.bpm, pair.slack() - WITHIN, pair.wave, pair.rate, off.len(), &off[..off.len().min(SHOWN)]);
    let (first, last) = (minutes[0], minutes[pair.minutes - 1]);
    assert!(last.1.abs() <= first.1.abs(), "wanted {what}, {}, no further from its own samples' frames in its last minute than in its first, with no slow slide; the worst from its own sample's frame by minute {:?}, from the playback grid {:?}", pair.named(), minutes.iter().map(|minute| minute.1).collect::<Vec<i64>>(), minutes.iter().map(|minute| minute.0).collect::<Vec<i64>>());
}

#[test]
fn a_five_minute_44_1_khz_click_clip_in_ragged_blocks_holds_the_48_khz_grid_and_opens_sample_for_sample_as_in_even_blocks() {
    let (mut peaks, mut opening) = (Peaks::new(), Opening::new());
    play(&CD_AT_STUDIO.song(CD_AT_STUDIO.bpm), CD_AT_STUDIO.rate, &cd_clicks(), CD_AT_STUDIO.heard(), &RAGGED, |left, right| {
        peaks.feed(left);
        opening.feed(left, right);
    });
    holds(&peaks.at, CD_AT_STUDIO, "a 44.1 kHz click clip played at 48 kHz in ragged blocks");
    let apart = channels_apart(&opening.channels, &Opening::even().channels);
    assert_eq!(apart, [None, None], "wanted the first {OPENING_BEATS} beats of {} in ragged blocks of {RAGGED:?} to match blocks of {BLOCK} sample for sample, got the first frames apart (left, right) {apart:?}", CD_AT_STUDIO.named());
}

#[test]
fn a_five_minute_48_khz_click_clip_holds_the_44_1_khz_grid_through_its_last_minute() {
    holds(&STUDIO_AT_CD.clicks(), STUDIO_AT_CD, "a 48 kHz click clip played at 44.1 kHz");
}

#[test]
fn a_two_minute_44_1_khz_click_clip_holds_the_96_khz_grid_through_its_last_minute() {
    holds(&CD_AT_HIGH.clicks(), CD_AT_HIGH, "a 44.1 kHz click clip played at 96 kHz");
}

#[test]
fn a_four_minute_96_khz_click_clip_played_at_96_khz_lands_every_click_exactly_on_the_grid_past_the_last_whole_f32_frame() {
    assert!(HIGH_AT_HIGH.grid(HIGH_AT_HIGH.beats() - OPENING_BEATS) > LAST_WHOLE_F32_FRAME, "wanted {} to play its last minute past frame {LAST_WHOLE_F32_FRAME}, where counting in f32 would start to skip frames", HIGH_AT_HIGH.named());
    let grid: Vec<usize> = (0..=HIGH_AT_HIGH.beats()).map(|beat| HIGH_AT_HIGH.grid(beat)).collect();
    let clicks = HIGH_AT_HIGH.clicks();
    let apart: Vec<(usize, usize, usize)> = clicks.iter().zip(&grid).enumerate().filter(|(_, (heard, wanted))| heard != wanted).map(|(beat, (&heard, &wanted))| (beat, wanted, heard)).take(SHOWN).collect();
    assert!(clicks == grid, "wanted every click of {} exactly on round(beat × 96000 × 60 / 174), the wave's own rate and the playback's alike, {} clicks; got {} clicks, the first apart as (beat, grid frame, heard frame) {apart:?}", HIGH_AT_HIGH.named(), grid.len(), clicks.len());
}

#[test]
fn a_five_minute_44_1_khz_click_clip_opens_sample_for_sample_alike_at_any_song_tempo() {
    let apart = channels_apart(&Opening::played(SLOW_BPM).channels, &Opening::even().channels);
    assert_eq!(apart, [None, None], "wanted the first minute of {} to sound sample for sample alike in songs at {SLOW_BPM} and {STUDIO_BPM} bpm, a clip played at its own speed and not stretched to the tempo, got the first frames apart (left, right) {apart:?}", CD_AT_STUDIO.named());
}

#[test]
fn the_first_minute_of_a_five_minute_44_1_khz_click_clip_exports_sample_for_sample_as_it_plays_live() {
    let end = OPENING_BEATS as i32 * TICKS_PER_BEAT + TICKS_PER_BEAT / 2;
    let exported = support::bounce(&CD_AT_STUDIO.song(CD_AT_STUDIO.bpm), &[cd_clicks()], (0, end), Tail::Cut).expect("wanted the clip's first minute to export");
    let opening = Opening::even();
    let mut live = Wav::new(opening.frames);
    live.append(&opening.channels[0], &opening.channels[1]);
    let live = live.finish();
    let frames = |bytes: &[u8]| bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.to_vec();
    let (live, exported) = (frames(&live), frames(&exported));
    assert_eq!(exported.len(), opening.frames, "wanted the export of {OPENING_BEATS} and a half beats of {} exactly {} frames long", CD_AT_STUDIO.named(), opening.frames);
    let parted: Vec<usize> = (0..opening.frames).filter(|&frame| live[frame] != exported[frame]).collect();
    let shown: Vec<_> = parted.iter().take(SHOWN).map(|&frame| (frame, live[frame], exported[frame])).collect();
    assert!(parted.is_empty(), "wanted the export of {} to match live playback written the same way, sample for sample; {} of {} frames apart, the first as (frame, live bytes, exported bytes) {shown:?}", CD_AT_STUDIO.named(), parted.len(), opening.frames);
}
