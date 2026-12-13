use bp::audio::{Audio, Renderer, Tail};
use bp::project::{Clip, Project, TICKS_PER_BEAT, Track};
use bp::wav::{Depth, Wav, Wave};
use std::collections::VecDeque;
use std::sync::Arc;
use support::{BLOCK, GAP, WITHIN, pcm16};

const MINUTES: usize = 10;
const SECONDS_PER_MINUTE: f64 = 60.0;
const CD_RATE: f64 = 44_100.0;
const STUDIO_RATE: f64 = 48_000.0;
const HIGH_RATE: f64 = 96_000.0;
const STUDIO_BPM: f64 = 174.0;
const HIGH_BPM: f64 = 137.3;
const CD_AT_STUDIO: Pair = Pair { wave: CD_RATE, rate: STUDIO_RATE, bpm: STUDIO_BPM };
const STUDIO_AT_CD: Pair = Pair { wave: STUDIO_RATE, rate: CD_RATE, bpm: STUDIO_BPM };
const CD_AT_HIGH: Pair = Pair { wave: CD_RATE, rate: HIGH_RATE, bpm: HIGH_BPM };
const STUDIO_AT_STUDIO: Pair = Pair { wave: STUDIO_RATE, rate: STUDIO_RATE, bpm: STUDIO_BPM };
const SONG_TEMPOS: [f64; 2] = [120.0, STUDIO_BPM];
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const CLICKS: &str = "clicks";
const CLICK_LEVEL: i16 = 16_384;
const HEARD: f32 = 1e-3;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SCALE: f32 = 8_388_608.0;
const SHOWN: usize = 4;

fn at(beat: usize, rate: f64, bpm: f64) -> usize {
    (beat as f64 * rate * SECONDS_PER_MINUTE / bpm).round() as usize
}

#[derive(Clone, Copy)]
struct Pair {
    wave: f64,
    rate: f64,
    bpm: f64,
}

impl Pair {
    fn beats(self) -> usize {
        (MINUTES as f64 * self.bpm).floor() as usize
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

    fn heard(self) -> usize {
        self.grid(self.beats()) + (self.rate * SECONDS_PER_MINUTE / self.bpm / 2.0) as usize
    }

    fn minute(self, frame: usize) -> usize {
        ((frame as f64 / self.rate / SECONDS_PER_MINUTE) as usize).min(MINUTES - 1)
    }

    fn named(self) -> String {
        format!("a ten minute {} kHz wave of clicks at {} bpm played at {} kHz", self.wave / 1_000.0, self.bpm, self.rate / 1_000.0)
    }

    fn clicks(self) -> Arc<Wave> {
        let mut pcm = vec![0i16; self.sample(self.beats() + 1)];
        for beat in 0..=self.beats() {
            pcm[self.sample(beat)] = CLICK_LEVEL;
        }
        Arc::new(Wave::sound(String::from(CLICKS), self.wave, 1, Depth::Pcm16, pcm16(pcm)))
    }

    fn song(self, bpm: f64) -> Project {
        let seconds = self.sample(self.beats() + 1) as f64 / self.wave;
        let beats = (seconds * bpm / SECONDS_PER_MINUTE).ceil() as i32 + 1;
        let mut project = Project::new();
        project.bpm = bpm;
        project.tracks = vec![Track { clips: vec![Clip::audio(0, beats * TICKS_PER_BEAT, String::from(CLICKS), String::from(CLICKS))], ..Track::audio() }];
        project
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

struct Player {
    _audio: Audio,
    renderer: Renderer,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Player {
    fn playing(project: &Project, rate: f64, wave: &Arc<Wave>) -> Player {
        let (mut audio, mut renderer) = Audio::open(rate, MAX_FRAMES, support::inline());
        renderer.patient();
        audio.sync(project, None, &[], std::slice::from_ref(wave));
        audio.play(0.0);
        Player { _audio: audio, renderer, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES] }
    }

    fn of(pair: Pair, wave: &Arc<Wave>) -> Player {
        Player::playing(&pair.song(pair.bpm), pair.rate, wave)
    }

    fn render(&mut self, n: usize) -> (&[f32], &[f32]) {
        self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
        (&self.left[..n], &self.right[..n])
    }

    fn clicks(&mut self, frames: usize, mut sizes: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut peaks = Peaks::new();
        while peaks.frame < frames {
            let n = sizes.next().unwrap_or(BLOCK).min(frames - peaks.frame);
            peaks.feed(self.render(n).0);
        }
        peaks.at
    }

    fn even(&mut self, frames: usize) -> Vec<usize> {
        self.clicks(frames, std::iter::repeat(BLOCK))
    }
}

fn steps(frame: &[u8; BYTES_PER_FRAME]) -> [i32; 2] {
    [0, 3].map(|at| i32::from_le_bytes([0, frame[at], frame[at + 1], frame[at + 2]]) >> 8)
}

fn sample(frame: &[u8; BYTES_PER_FRAME]) -> f32 {
    steps(frame)[0] as f32 / SCALE
}

fn exported(pair: Pair, wave: &Arc<Wave>) -> Vec<u8> {
    let end = pair.beats() as i32 * TICKS_PER_BEAT + TICKS_PER_BEAT / 2;
    let bytes = support::bounce(&pair.song(pair.bpm), std::slice::from_ref(wave), (0, end), Tail::Cut).expect("wanted the ten minute clip to export");
    let frames = ((pair.beats() as f64 + 0.5) * pair.rate * SECONDS_PER_MINUTE / pair.bpm).round() as usize;
    assert_eq!((bytes.len() - HEADER) / BYTES_PER_FRAME, frames, "wanted the export of {} and a half beats of {} exactly {frames} frames long", pair.beats(), pair.named());
    bytes
}

fn holds(clicks: &[usize], pair: Pair, count: usize, what: &str) {
    let rows: Vec<(usize, i64, i64)> = clicks.iter().enumerate().map(|(beat, &frame)| (beat, frame as i64 - pair.grid(beat) as i64, frame as i64 - pair.lands(beat) as i64)).collect();
    let mut minutes = [(0i64, 0i64); MINUTES];
    for &(beat, grid, own) in &rows {
        let minute = &mut minutes[pair.minute(pair.grid(beat))];
        minute.0 = if grid.abs() > minute.0.abs() { grid } else { minute.0 };
        minute.1 = if own.abs() > minute.1.abs() { own } else { minute.1 };
    }
    let most = |pick: fn(&(usize, i64, i64)) -> i64| rows.iter().max_by_key(|row| pick(row).abs()).map_or((0, 0), |row| (row.0, pick(row)));
    let ((grid_beat, grid), (own_beat, own)) = (most(|row| row.1), most(|row| row.2));
    println!("{what}: {} Hz from a {} Hz wave at {} bpm, {} clicks for {count} beats, the worst {grid:+} frames from the playback grid at beat {grid_beat} and {own:+} from its own sample's frame at beat {own_beat}; the worst by minute from the grid {:?}, from its own sample's frame {:?}", pair.rate, pair.wave, pair.bpm, clicks.len(), minutes.map(|minute| minute.0), minutes.map(|minute| minute.1));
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
    let (first, last) = (minutes[0], minutes[MINUTES - 1]);
    assert!(last.1.abs() <= first.1.abs(), "wanted {what}, {}, no further from its own samples' frames in its tenth minute than in its first, with no slow slide; the worst from its own sample's frame by minute {:?}, from the playback grid {:?}", pair.named(), minutes.map(|minute| minute.1), minutes.map(|minute| minute.0));
}

#[test]
fn a_ten_minute_44_1_khz_click_clip_holds_the_48_khz_grid_through_its_last_minute() {
    let wave = CD_AT_STUDIO.clicks();
    let clicks = Player::of(CD_AT_STUDIO, &wave).even(CD_AT_STUDIO.heard());
    holds(&clicks, CD_AT_STUDIO, CD_AT_STUDIO.beats() + 1, "a 44.1 kHz click clip played at 48 kHz");
}

#[test]
fn a_ten_minute_48_khz_click_clip_holds_the_44_1_khz_grid_through_its_last_minute() {
    let wave = STUDIO_AT_CD.clicks();
    let clicks = Player::of(STUDIO_AT_CD, &wave).even(STUDIO_AT_CD.heard());
    holds(&clicks, STUDIO_AT_CD, STUDIO_AT_CD.beats() + 1, "a 48 kHz click clip played at 44.1 kHz");
}

#[test]
fn a_ten_minute_44_1_khz_click_clip_holds_the_96_khz_grid_through_its_last_minute() {
    let wave = CD_AT_HIGH.clicks();
    let clicks = Player::of(CD_AT_HIGH, &wave).even(CD_AT_HIGH.heard());
    holds(&clicks, CD_AT_HIGH, CD_AT_HIGH.beats() + 1, "a 44.1 kHz click clip played at 96 kHz");
}

#[test]
fn a_ten_minute_48_khz_click_clip_played_at_48_khz_lands_every_click_exactly_on_the_grid() {
    let wave = STUDIO_AT_STUDIO.clicks();
    let clicks = Player::of(STUDIO_AT_STUDIO, &wave).even(STUDIO_AT_STUDIO.heard());
    holds(&clicks, STUDIO_AT_STUDIO, STUDIO_AT_STUDIO.beats() + 1, "a 48 kHz click clip played at 48 kHz");
    let apart: Vec<(usize, usize, usize)> = clicks.iter().enumerate().filter(|&(beat, &frame)| frame != STUDIO_AT_STUDIO.grid(beat)).map(|(beat, &frame)| (beat, STUDIO_AT_STUDIO.grid(beat), frame)).collect();
    assert!(apart.is_empty(), "wanted every click of {} exactly on round(beat × 48000 × 60 / 174), the wave's own rate and the playback's alike; {} apart, the first as (beat, grid frame, heard frame) {:?}", STUDIO_AT_STUDIO.named(), apart.len(), &apart[..apart.len().min(SHOWN)]);
}

#[test]
fn a_ten_minute_44_1_khz_click_clip_plays_at_its_own_speed_at_any_song_tempo() {
    let wave = CD_AT_STUDIO.clicks();
    let mut players = SONG_TEMPOS.map(|bpm| Player::playing(&CD_AT_STUDIO.song(bpm), CD_AT_STUDIO.rate, &wave));
    let total = CD_AT_STUDIO.heard();
    let (mut done, mut parted, mut first) = (0, 0, None);
    let mut peaks = Peaks::new();
    while done < total {
        let n = BLOCK.min(total - done);
        let slow = players[0].render(n).0.to_vec();
        let fast = players[1].render(n).0;
        peaks.feed(&slow);
        for (index, (a, b)) in slow.iter().zip(fast).enumerate().filter(|(_, (a, b))| a.to_bits() != b.to_bits()) {
            parted += 1;
            first = first.or(Some((done + index, *a, *b)));
        }
        done += n;
    }
    holds(&peaks.at, CD_AT_STUDIO, CD_AT_STUDIO.beats() + 1, "a 44.1 kHz click clip of 174 bpm played at 48 kHz in a 120 bpm song");
    assert!(parted == 0, "wanted {} to sound sample for sample alike in songs at {:?} bpm, a clip played at its own speed and not stretched to the tempo; {parted} of {total} frames apart, the first as (frame, at {} bpm, at {} bpm) {first:?}", CD_AT_STUDIO.named(), SONG_TEMPOS, SONG_TEMPOS[0], SONG_TEMPOS[1]);
}

#[test]
fn ragged_blocks_play_the_ten_minute_44_1_khz_click_clip_sample_for_sample_as_even_blocks_at_48_khz() {
    let wave = CD_AT_STUDIO.clicks();
    let (mut ragged, mut even) = (Player::of(CD_AT_STUDIO, &wave), Player::of(CD_AT_STUDIO, &wave));
    let total = CD_AT_STUDIO.heard();
    let (mut sizes, mut waiting, mut done, mut parted, mut first) = (RAGGED.iter().copied().cycle(), VecDeque::new(), 0, 0, None);
    let (mut cut, mut whole) = (Peaks::new(), Peaks::new());
    while done < total {
        let n = sizes.next().unwrap_or(BLOCK).min(total - done);
        while waiting.len() < n {
            let block = even.render(BLOCK).0;
            whole.feed(block);
            waiting.extend(block.iter().copied());
        }
        let block = ragged.render(n).0;
        cut.feed(block);
        for (index, &sample) in block.iter().enumerate() {
            let wanted = waiting.pop_front().unwrap_or(f32::NAN);
            if sample.to_bits() != wanted.to_bits() {
                parted += 1;
                first = first.or(Some((done + index, sample, wanted)));
            }
        }
        done += n;
    }
    holds(&cut.at, CD_AT_STUDIO, CD_AT_STUDIO.beats() + 1, "a 44.1 kHz click clip played at 48 kHz in ragged blocks");
    let minute = first.map_or(0, |(frame, _, _)| CD_AT_STUDIO.minute(frame) + 1);
    assert!(parted == 0, "wanted {} in ragged blocks of {RAGGED:?} to match blocks of {BLOCK} sample for sample for ten minutes; {parted} of {total} frames apart, the first as (frame, ragged, even) {first:?} in minute {minute}", CD_AT_STUDIO.named());
    let even_clicks = &whole.at[..whole.at.partition_point(|&frame| frame < total)];
    assert!(cut.at == even_clicks, "wanted {} clicking on the same frames in ragged blocks as in blocks of {BLOCK}, {} ragged and {} even clicks", CD_AT_STUDIO.named(), cut.at.len(), even_clicks.len());
}

#[test]
fn a_ten_minute_export_of_a_44_1_khz_click_clip_holds_the_48_khz_grid() {
    let wave = CD_AT_STUDIO.clicks();
    let bytes = exported(CD_AT_STUDIO, &wave);
    let mut peaks = Peaks::new();
    for frames in bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.chunks(BLOCK) {
        peaks.feed(&frames.iter().map(sample).collect::<Vec<f32>>());
    }
    holds(&peaks.at, CD_AT_STUDIO, CD_AT_STUDIO.beats() + 1, "the exported 44.1 kHz click clip at 48 kHz");
}

#[test]
fn a_ten_minute_export_of_a_44_1_khz_click_clip_matches_live_playback_sample_for_sample() {
    let wave = CD_AT_STUDIO.clicks();
    let bytes = exported(CD_AT_STUDIO, &wave);
    let file = bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
    let mut player = Player::of(CD_AT_STUDIO, &wave);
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
    let (most, at, live, exported) = worst;
    println!("the exported 44.1 kHz click clip at 48 kHz against live playback: {} frames, {parted} apart, the worst {most} steps of the 24-bit file at frame {at}", file.len());
    assert!(parted == 0, "wanted the ten minute export of {} to match live playback written the same way, sample for sample; {parted} of {} frames apart, the first as (frame, live, exported) {shown:?}, the worst {most} steps of the 24-bit file at frame {at}, minute {}, {live} live and {exported} exported", CD_AT_STUDIO.named(), file.len(), CD_AT_STUDIO.minute(at) + 1);
}
