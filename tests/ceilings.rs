use bp::app::{App, Event, Opened, Request};
use bp::audio::{self, Audio, Tail};
use bp::draw::{Fill, Rect, Tone};
use bp::face::{CELL, FRAME, PITCH};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Ceiling, Clip, DEFAULT_BPM, Fade, Fades, File, Project, Span, TICKS_PER_BEAT, Track};
use bp::wav::{self, Depth, Wav, Wave};
use std::f64::consts::{PI, TAU};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{BLOCK, HEIGHT, SAMPLE_RATE, WIDTH, call, centre, channels_apart, clip_block, frames, painted, pcm16, resumed_reading, wave_body};

const NAME: &str = "pops";
const PATH: &str = "/x/pops.wav";
const SONG: &str = "/ceilings/songs/song.json";
const CLIP: &str = "tracks/0/clips/0";
const WAVE: &str = "tracks/0/clips/0/wave";
const CEILINGS: &str = "tracks/0/clips/0/wave/ceilings";
const FILE_SECONDS: f64 = 4.0;
const CLIP_BEATS: i32 = 8;
const FULL_SCALE: f64 = 32_768.0;
const BED: f64 = 0.1;
const POP_LEFT: f64 = 0.4;
const POP_RIGHT: f64 = 0.5;
const BURST: usize = 48;
const SPIKE: usize = 1;
const BOX: Ceiling = Ceiling { from: 1.0, to: 2.0, level: -6.0 };
const LOWER: Ceiling = Ceiling { from: 1.5, to: 2.5, level: -12.0 };
const CLIP_DB: f64 = 1.0;
const LIFTED: Span = Span { from: 1.4, to: 1.6, level: 3.0 };
const RISE: Fade = Fade { from: 0.25, to: 1.5, bend: 0.0, floor: 0.0 };
const INSIDE: [f64; 3] = [1.25, 1.5, 1.75];
const OUTSIDE: [f64; 2] = [0.5, 2.5];
const LOUD_OUTSIDE: f64 = 2.5;
const OVERLAPPED: [f64; 3] = [1.25, 1.75, 2.25];
const MIDDLE: f64 = 1.5;
const NEAR_EDGE: usize = 96;
const ATTACK_SECONDS: f64 = 0.003;
const RELEASE_SECONDS: f64 = 0.012;
const RAMP_SLACK_SECONDS: f64 = 0.0005;
const TOUCH_DB: f64 = 0.05;
const RESAMPLED_TOUCH_DB: f64 = 0.1;
const AROUND_SECONDS: f64 = 0.02;
const LINKED: f64 = 1e-6;
const SLACK: f64 = 1e-3;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const EVEN: [usize; 1] = [BLOCK];
const CD_RATE: f64 = 44_100.0;
const HIGH_RATE: f64 = 96_000.0;
const EXPORT_BEATS: i32 = 10;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SCALE_24: f64 = 8_388_608.0;
const EDGE: usize = 128;
const STEP: f32 = 1.0 / 32_768.0;
const WAVE_SHOWN: &str = ",\"aside\":\"wave\",\"picked\":[[0,0]]";
const LOOPED: &str = ",\"loopStartBeat\":0,\"loopEndBeat\":8";
const REVERSED: &str = "pops reverse";
const CUT: &str = "pops cut";
const BOUNCED: &str = "Master Bounce";
const FLATTENED: &str = "drums";
const TALL: i32 = 1400;
const RAIL: i32 = 45;
const RAIL_STEP: usize = 2;
const RAIL_W: i32 = 1900;
const TICK: f32 = 1.0 / 60.0;
const PATIENCE: Duration = Duration::from_secs(120);
const KEPT_DIFFERENTLY: &str = "Kept differently";
const LANDED_ELSEWHERE: &str = "Nodes and entries landed elsewhere";
const TOO_LOW_DB: f64 = -80.0;
const TOO_HIGH_DB: f64 = 4.0;
const TOO_SHORT_SECONDS: f64 = 0.005;
const STRIKES: &str = "strikes";
const STRUCK_SECONDS: [f64; 3] = [0.5, 1.0, 1.5];
const STRIKE_FRAMES: usize = 4_800;
const STRIKE_HZ: f64 = 1_000.0;
const STRIKE_PEAK: f64 = 16_384.0;
const STRUCK_BOX: Ceiling = Ceiling { from: 0.52, to: 0.56, level: -9.0 };
const ROUNDED: f64 = 1e-9;

fn bump(frame: usize, at: usize, width: usize) -> f64 {
    let away = frame.abs_diff(at);
    if away >= width { 0.0 } else { 0.5 + 0.5 * (PI * away as f64 / width as f64).cos() }
}

fn quantum(level: f64) -> i16 {
    (level * FULL_SCALE).round() as i16
}

fn sound(centres: &[usize], left: f64, right: f64, width: usize) -> Wave {
    let pcm = (0..frames(FILE_SECONDS))
        .flat_map(|frame| {
            let lift: f64 = centres.iter().map(|&centre| bump(frame, centre, width)).sum();
            [quantum(BED + left * lift), quantum(-(BED + right * lift))]
        })
        .collect();
    Wave::sound(String::from(NAME), SAMPLE_RATE, 2, Depth::Pcm16, pcm16(pcm))
}

fn at(seconds: &[f64]) -> Vec<usize> {
    seconds.iter().map(|&second| frames(second)).collect()
}

fn pops() -> Wave {
    sound(&at(&[INSIDE.as_slice(), OUTSIDE.as_slice()].concat()), POP_LEFT, POP_RIGHT, BURST)
}

fn shaped(ceilings: &[Ceiling]) -> File {
    File { level: CLIP_DB, spans: vec![LIFTED], ceilings: ceilings.to_vec(), fades: Fades { rise: Some(RISE), fall: None }, ..File::new(String::from(NAME)) }
}

fn bare(ceilings: &[Ceiling]) -> File {
    File { ceilings: ceilings.to_vec(), ..File::new(String::from(NAME)) }
}

fn song(file: File) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = Track { name: String::from(FLATTENED), ..Track::audio() };
    project.tracks[0].clips = vec![Clip { file: Some(file), ..Clip::audio(0, CLIP_BEATS * TICKS_PER_BEAT, String::from(NAME), String::from(NAME)) }];
    project
}

fn heard_for(project: &Project, waves: &[Arc<Wave>], rate: f64, sizes: &[usize], frames: usize) -> [Vec<f32>; 2] {
    let (mut audio, mut renderer) = Audio::open(rate, MAX_FRAMES, support::inline());
    renderer.patient();
    audio.sync(project, None, &[], waves);
    audio.play(0.0);
    let (mut l, mut r) = (vec![0.0; MAX_FRAMES], vec![0.0; MAX_FRAMES]);
    let mut out = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
    let mut sizes = sizes.iter().copied().cycle();
    while out[0].len() < frames {
        let n = sizes.next().unwrap_or(BLOCK).min(frames - out[0].len());
        renderer.render(&mut l[..n], &mut r[..n]);
        out[0].extend_from_slice(&l[..n]);
        out[1].extend_from_slice(&r[..n]);
    }
    out
}

fn heard(project: &Project, waves: &[Arc<Wave>], rate: f64, sizes: &[usize]) -> [Vec<f32>; 2] {
    heard_for(project, waves, rate, sizes, (FILE_SECONDS * rate).round() as usize)
}

fn inside(ceiling: Ceiling, rate: f64) -> Range<usize> {
    (ceiling.from * rate).ceil() as usize..(ceiling.to * rate).ceil() as usize
}

fn ramped(range: &Range<usize>, rate: f64) -> Range<usize> {
    range.start - (ATTACK_SECONDS * rate).ceil() as usize..range.end + (RELEASE_SECONDS * rate).ceil() as usize
}

fn around(range: &Range<usize>, rate: f64) -> Range<usize> {
    let margin = (AROUND_SECONDS * rate) as usize;
    range.start - margin..range.end + margin
}

fn db(level: f64) -> f64 {
    20.0 * level.log10()
}

fn side(channel: usize) -> &'static str {
    if channel == 0 { "left" } else { "right" }
}

struct Over {
    channel: usize,
    frame: usize,
    level: f32,
    ceiling: f32,
}

impl Over {
    fn said(&self, rate: f64) -> String {
        format!("the {} channel at frame {} ({:.6} s) played {} ({:.4} dB) against a ceiling of {} ({:.4} dB)", side(self.channel), self.frame, self.frame as f64 / rate, self.level, db(f64::from(self.level)), self.ceiling, db(f64::from(self.ceiling)))
    }
}

fn loudest_over(heard: &[Vec<f32>; 2], frames: Range<usize>, ceiling_at: impl Fn(usize) -> f32) -> Option<Over> {
    let mut worst: Option<Over> = None;
    for frame in frames {
        let ceiling = ceiling_at(frame);
        for (channel, samples) in heard.iter().enumerate() {
            let level = samples[frame].abs();
            let beyond = !(level <= ceiling);
            if beyond && worst.as_ref().is_none_or(|known| level / ceiling > known.level / known.ceiling || level.is_nan()) {
                worst = Some(Over { channel, frame, level, ceiling });
            }
        }
    }
    worst
}

fn loudest_near(heard: &[Vec<f32>; 2], centre: usize, rate: f64) -> f64 {
    let margin = (AROUND_SECONDS * rate) as usize;
    heard.iter().flat_map(|samples| samples[centre - margin..centre + margin].iter()).fold(0.0f64, |loudest, sample| loudest.max(f64::from(sample.abs())))
}

fn touched(heard: &[Vec<f32>; 2], pops: &[f64], rate: f64, ceiling_of: impl Fn(f64) -> f64, within_db: f64) -> Vec<String> {
    pops.iter()
        .filter_map(|&seconds| {
            let (loudest, ceiling) = (db(loudest_near(heard, (seconds * rate).round() as usize, rate)), db(ceiling_of(seconds)));
            (loudest > ceiling || loudest < ceiling - within_db).then(|| format!("the pop at {seconds} s peaked at {loudest:.4} dB under a ceiling of {ceiling:.4} dB"))
        })
        .collect()
}

fn gains(boxed: &[Vec<f32>; 2], plain: &[Vec<f32>; 2], channel: usize, frames: Range<usize>) -> Vec<(usize, f64)> {
    frames.map(|frame| (frame, f64::from(boxed[channel][frame]) / f64::from(plain[channel][frame]))).collect()
}

fn lowest(gains: &[(usize, f64)]) -> f64 {
    gains.iter().map(|&(_, gain)| gain).fold(1.0, f64::min)
}

fn steepest(gains: &[(usize, f64)]) -> (usize, f64, f64, f64) {
    gains.windows(2).map(|pair| (pair[0].0, (pair[1].1 - pair[0].1).abs(), pair[0].1, pair[1].1)).fold((0, 0.0, 1.0, 1.0), |worst, next| if next.1 > worst.1 || next.1.is_nan() { next } else { worst })
}

fn ramp_bound(lowest: f64, rate: f64) -> f64 {
    (1.0 - lowest) * PI / (2.0 * ATTACK_SECONDS * rate) * (1.0 + SLACK)
}

fn first_touched_outside(boxed: &[Vec<f32>; 2], plain: &[Vec<f32>; 2], inside: &Range<usize>) -> Option<(usize, usize, f32, f32)> {
    (0..2).find_map(|channel| (0..boxed[channel].len()).filter(|frame| !inside.contains(frame)).find(|&frame| boxed[channel][frame].to_bits() != plain[channel][frame].to_bits()).map(|frame| (channel, frame, boxed[channel][frame], plain[channel][frame])))
}

fn main_song(ceilings: &[Ceiling]) -> Project {
    song(shaped(ceilings))
}

fn main_waves() -> Vec<Arc<Wave>> {
    vec![Arc::new(pops())]
}

fn holds_at(rate: f64) {
    let waves = main_waves();
    let boxed = heard(&main_song(&[BOX]), &waves, rate, &EVEN);
    let plain = heard(&main_song(&[]), &waves, rate, &EVEN);
    let ceiling = BOX.gain() as f32;
    let loud = loudest_near(&plain, (LOUD_OUTSIDE * rate).round() as usize, rate);
    assert!(loud > f64::from(ceiling), "wanted the pop outside the box heard louder than the ceiling at {rate} Hz, so the render plays, got {loud}");
    if let Some(over) = loudest_over(&boxed, inside(BOX, rate), |_| ceiling) {
        panic!("wanted no sample inside the box louder than its ceiling at {rate} Hz output; {}", over.said(rate));
    }
    let missed = touched(&boxed, &INSIDE, rate, |_| BOX.gain(), RESAMPLED_TOUCH_DB);
    assert!(missed.is_empty(), "wanted every pop inside the box turned down to within {RESAMPLED_TOUCH_DB} dB of the ceiling at {rate} Hz, not muted; {}", missed.join("; "));
}

#[test]
fn a_pop_inside_a_box_never_plays_louder_than_its_top_edge_in_either_channel_after_clip_gain_spans_and_fades() {
    let waves = main_waves();
    let plain = heard(&main_song(&[]), &waves, SAMPLE_RATE, &EVEN);
    let ceiling = BOX.gain() as f32;
    for seconds in INSIDE {
        let loudest = loudest_near(&plain, frames(seconds), SAMPLE_RATE);
        assert!(loudest > f64::from(ceiling), "wanted the pop at {seconds} s louder than the ceiling with no box, after the clip's gain, span and fade, got {loudest}");
    }
    let peak = (0..2).map(|channel| plain[channel][frames(LOUD_OUTSIDE)].abs()).fold(0.0f32, f32::max);
    assert_eq!(peak as f64, loudest_near(&plain, frames(LOUD_OUTSIDE), SAMPLE_RATE), "wanted each pop heard on its own frame of the file");
    let boxed = heard(&main_song(&[BOX]), &waves, SAMPLE_RATE, &EVEN);
    if let Some(over) = loudest_over(&boxed, inside(BOX, SAMPLE_RATE), |_| ceiling) {
        panic!("wanted no sample inside the box louder than its ceiling, either channel, above or below the middle; {}", over.said(SAMPLE_RATE));
    }
}

#[test]
fn each_pop_inside_a_box_is_turned_down_just_until_it_touches_the_ceiling() {
    let waves = main_waves();
    let boxed = heard(&main_song(&[BOX]), &waves, SAMPLE_RATE, &EVEN);
    let missed = touched(&boxed, &INSIDE, SAMPLE_RATE, |_| BOX.gain(), TOUCH_DB);
    assert!(missed.is_empty(), "wanted every pop inside the box to peak within {TOUCH_DB} dB under the ceiling, the clip's gain, span and fade counted; {}", missed.join("; "));
}

#[test]
fn outside_the_box_the_clip_plays_sample_for_sample_as_with_no_box() {
    let waves = main_waves();
    let boxed = heard(&main_song(&[BOX]), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&main_song(&[]), &waves, SAMPLE_RATE, &EVEN);
    let inside = inside(BOX, SAMPLE_RATE);
    if let Some((channel, frame, got, wanted)) = first_touched_outside(&boxed, &plain, &inside) {
        panic!("wanted every sample outside the box, frames {inside:?} aside, as with no box; the {} channel at frame {frame} ({:.6} s) played {got}, with no box {wanted}", side(channel), frame as f64 / SAMPLE_RATE);
    }
    let loud = loudest_near(&boxed, frames(LOUD_OUTSIDE), SAMPLE_RATE);
    assert!(loud > BOX.gain(), "wanted the pop past the box left louder than the box's ceiling, got {loud}");
}

#[test]
fn inside_a_box_only_the_loudest_moments_are_turned_down() {
    let waves = main_waves();
    let boxed = heard(&main_song(&[BOX]), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&main_song(&[]), &waves, SAMPLE_RATE, &EVEN);
    let margin = (AROUND_SECONDS * SAMPLE_RATE) as usize;
    let quiet = |frame: &usize| INSIDE.iter().all(|&seconds| frame.abs_diff(frames(seconds)) > margin);
    let touched = (0..2).find_map(|channel| inside(BOX, SAMPLE_RATE).filter(quiet).find(|&frame| boxed[channel][frame].to_bits() != plain[channel][frame].to_bits()).map(|frame| (channel, frame)));
    if let Some((channel, frame)) = touched {
        panic!("wanted the box to leave alone everything more than {AROUND_SECONDS} s from a pop, all of it under the ceiling; the {} channel at frame {frame} played {} where the clip with no box plays {}", side(channel), boxed[channel][frame], plain[channel][frame]);
    }
}

#[test]
fn one_gain_turns_both_channels_down_together_when_only_one_swings_past_the_ceiling() {
    let waves = [Arc::new(sound(&at(&INSIDE), 0.0, POP_RIGHT, BURST))];
    let boxed = heard(&song(bare(&[BOX])), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&song(bare(&[])), &waves, SAMPLE_RATE, &EVEN);
    let range = inside(BOX, SAMPLE_RATE);
    let (left, right) = (gains(&boxed, &plain, 0, range.clone()), gains(&boxed, &plain, 1, range));
    let parted = left.iter().zip(&right).map(|(&(frame, l), &(_, r))| (frame, l, r, (l - r).abs())).fold((0, 1.0, 1.0, 0.0), |worst, next| if next.3 > worst.3 { next } else { worst });
    assert!(parted.3 <= LINKED, "wanted one gain on both channels, got {} on the left and {} on the right at frame {}", parted.1, parted.2, parted.0);
    assert!(lowest(&left) < 1.0, "wanted the left channel, never near the ceiling itself, turned down with the right swinging below the middle past it, its lowest gain was {}", lowest(&left));
    if let Some(over) = loudest_over(&boxed, inside(BOX, SAMPLE_RATE), |_| BOX.gain() as f32) {
        panic!("wanted the swing below the middle held under the ceiling; {}", over.said(SAMPLE_RATE));
    }
}

#[test]
fn the_gain_never_steps_more_than_a_three_millisecond_ramp_allows() {
    let waves = main_waves();
    let boxed = heard(&main_song(&[BOX]), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&main_song(&[]), &waves, SAMPLE_RATE, &EVEN);
    let gains = gains(&boxed, &plain, 0, around(&inside(BOX, SAMPLE_RATE), SAMPLE_RATE));
    let (lowest, (frame, step, from, to)) = (lowest(&gains), steepest(&gains));
    let bound = ramp_bound(lowest, SAMPLE_RATE);
    assert!(lowest < 1.0, "wanted the pops turned down at all, the lowest gain was {lowest}");
    assert!(step <= bound, "wanted no click: the gain never moving between two samples by more than a 3 ms raised-cosine ramp from 1 to {lowest:.4} does, {bound:.6}; it moved {step:.6}, from {from:.6} to {to:.6}, at frame {frame} ({:.6} s)", frame as f64 / SAMPLE_RATE);
}

#[test]
fn the_gain_ramps_down_over_about_3_ms_before_a_pop_and_back_over_about_12_ms_after() {
    let wave = sound(&at(&[MIDDLE]), POP_LEFT, POP_RIGHT, BURST);
    let ceiling = BOX.gain();
    let range = inside(BOX, SAMPLE_RATE);
    let needed: Vec<usize> = range.clone().filter(|&frame| wave.samples[frame * 2..frame * 2 + 2].iter().any(|&sample| f64::from(sample).abs() > ceiling)).collect();
    let (Some(&first_needed), Some(&last_needed)) = (needed.first(), needed.last()) else {
        panic!("wanted the pop louder than the ceiling in the file");
    };
    let waves = [Arc::new(wave)];
    let boxed = heard(&song(bare(&[BOX])), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&song(bare(&[])), &waves, SAMPLE_RATE, &EVEN);
    let dipped: Vec<usize> = gains(&boxed, &plain, 0, range).into_iter().filter(|&(_, gain)| gain < 1.0).map(|(frame, _)| frame).collect();
    let (Some(&first_dipped), Some(&last_dipped)) = (dipped.first(), dipped.last()) else {
        panic!("wanted the gain turned down around the pop");
    };
    let (ramp_in, ramp_out) = ((first_needed - first_dipped) as f64 / SAMPLE_RATE, (last_dipped - last_needed) as f64 / SAMPLE_RATE);
    assert!((ramp_in - ATTACK_SECONDS).abs() <= RAMP_SLACK_SECONDS, "wanted the gain to start down about {} ms before the first sample over the ceiling, frame {first_needed}, it started {:.3} ms before, at frame {first_dipped}", ATTACK_SECONDS * 1e3, ramp_in * 1e3);
    assert!((ramp_out - RELEASE_SECONDS).abs() <= RAMP_SLACK_SECONDS, "wanted the gain back to 1 about {} ms after the last sample over the ceiling, frame {last_needed}, it came back {:.3} ms after, at frame {last_dipped}", RELEASE_SECONDS * 1e3, ramp_out * 1e3);
}

fn edge_problems(spike: usize) -> Vec<String> {
    let waves = [Arc::new(sound(&[spike], POP_LEFT, POP_RIGHT, SPIKE))];
    let boxed = heard(&song(bare(&[BOX])), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&song(bare(&[])), &waves, SAMPLE_RATE, &EVEN);
    let range = inside(BOX, SAMPLE_RATE);
    let mut problems = Vec::new();
    let unboxed = plain[1][spike].abs();
    if unboxed <= BOX.gain() as f32 {
        problems.push(format!("the peak was never over the ceiling, {unboxed} with no box"));
    }
    if let Some(over) = loudest_over(&boxed, range.clone(), |_| BOX.gain() as f32) {
        problems.push(over.said(SAMPLE_RATE));
    }
    let gains = gains(&boxed, &plain, 0, around(&range, SAMPLE_RATE));
    let (lowest, (frame, step, from, to)) = (lowest(&gains), steepest(&gains));
    let bound = ramp_bound(lowest, SAMPLE_RATE);
    if step > bound {
        problems.push(format!("a click: the gain jumped from {from:.6} at frame {frame} to {to:.6} at frame {}, a step of {step:.6} where a 3 ms ramp down to {lowest:.6} steps at most {bound:.6}", frame + 1));
    }
    let reach = ramped(&range, SAMPLE_RATE);
    if let Some((channel, frame, got, wanted)) = first_touched_outside(&boxed, &plain, &reach) {
        problems.push(format!("more than one ramp outside the box, frames {reach:?} aside, the {} channel at frame {frame} played {got} where the clip with no box plays {wanted}", side(channel)));
    }
    problems
}

#[test]
fn a_peak_on_the_first_sample_of_a_box_stays_under_the_ceiling_without_a_click() {
    let first = inside(BOX, SAMPLE_RATE).start;
    let problems = edge_problems(first);
    assert!(problems.is_empty(), "wanted a peak on the box's first sample, frame {first}, under the ceiling of {} dB with no click, its ramp spilling past the box and nothing beyond one ramp of it touched; {}", BOX.level, problems.join("; "));
}

#[test]
fn a_peak_on_the_last_sample_of_a_box_stays_under_the_ceiling_without_a_click() {
    let last = inside(BOX, SAMPLE_RATE).end - 1;
    let problems = edge_problems(last);
    assert!(problems.is_empty(), "wanted a peak on the box's last sample, frame {last}, under the ceiling of {} dB with no click, its ramp spilling past the box and nothing beyond one ramp of it touched; {}", BOX.level, problems.join("; "));
}

fn touched_in(boxed: &[Vec<f32>; 2], plain: &[Vec<f32>; 2], frames: Range<usize>) -> bool {
    (0..2).any(|channel| frames.clone().any(|frame| boxed[channel][frame].to_bits() != plain[channel][frame].to_bits()))
}

#[test]
fn a_pop_near_either_edge_of_a_box_ramps_at_full_length_past_it_and_leaves_all_beyond_one_ramp_untouched() {
    let range = inside(BOX, SAMPLE_RATE);
    let reach = ramped(&range, SAMPLE_RATE);
    let pops = [range.start + NEAR_EDGE, range.end - 1 - NEAR_EDGE];
    let waves = [Arc::new(sound(&pops, POP_LEFT, POP_RIGHT, BURST))];
    let boxed = heard(&song(bare(&[BOX])), &waves, SAMPLE_RATE, &EVEN);
    let plain = heard(&song(bare(&[])), &waves, SAMPLE_RATE, &EVEN);
    if let Some((channel, frame, got, wanted)) = first_touched_outside(&boxed, &plain, &reach) {
        panic!("wanted the ramps around pops {NEAR_EDGE} samples inside the box's edges to reach no further than one ramp past them, frames {reach:?}; beyond, the {} channel at frame {frame} played {got} where the clip with no box plays {wanted}", side(channel));
    }
    assert!(touched_in(&boxed, &plain, reach.start..range.start), "wanted the 3 ms ramp in to the pop {NEAR_EDGE} samples inside the box's start kept at full length, reaching back past the box's first sample, frame {}", range.start);
    assert!(touched_in(&boxed, &plain, range.end..reach.end), "wanted the 12 ms ramp out of the pop {NEAR_EDGE} samples inside the box's end kept at full length, reaching on past the box's end, frame {}", range.end);
    let gains = gains(&boxed, &plain, 1, around(&range, SAMPLE_RATE));
    let (lowest, (frame, step, from, to)) = (lowest(&gains), steepest(&gains));
    let bound = ramp_bound(lowest, SAMPLE_RATE);
    assert!(step <= bound, "wanted no click near the box's edges: the gain jumped from {from:.6} at frame {frame} to {to:.6}, a step of {step:.6} where a 3 ms ramp down to {lowest:.6} steps at most {bound:.6}");
    if let Some(over) = loudest_over(&boxed, range, |_| BOX.gain() as f32) {
        panic!("wanted pops near the box's edges held under its ceiling; {}", over.said(SAMPLE_RATE));
    }
    let missed = touched(&boxed, &pops.map(|frame| frame as f64 / SAMPLE_RATE), SAMPLE_RATE, |_| BOX.gain(), TOUCH_DB);
    assert!(missed.is_empty(), "wanted pops near the box's edges turned down just to the ceiling; {}", missed.join("; "));
}

#[test]
fn where_boxes_overlap_the_lowest_ceiling_holds() {
    let boxes = [BOX, LOWER];
    let waves = [Arc::new(sound(&at(&OVERLAPPED), POP_LEFT, POP_RIGHT, BURST))];
    let boxed = heard(&song(bare(&boxes)), &waves, SAMPLE_RATE, &EVEN);
    let ceiling_of = |seconds: f64| boxes.iter().filter(|ceiling| ceiling.holds(seconds)).map(|ceiling| ceiling.gain()).fold(f64::INFINITY, f64::min);
    let both = BOX.from.min(LOWER.from)..BOX.to.max(LOWER.to);
    let range = (both.start * SAMPLE_RATE) as usize..(both.end * SAMPLE_RATE) as usize;
    if let Some(over) = loudest_over(&boxed, range, |frame| ceiling_of(frame as f64 / SAMPLE_RATE) as f32) {
        panic!("wanted every sample under the lowest ceiling of the boxes holding it; {}", over.said(SAMPLE_RATE));
    }
    let missed = touched(&boxed, &OVERLAPPED, SAMPLE_RATE, ceiling_of, TOUCH_DB);
    assert!(missed.is_empty(), "wanted the pops in one box, in both and in the other to touch {} dB, {} dB and {} dB; {}", BOX.level, LOWER.level, LOWER.level, missed.join("; "));
}

fn steps(frame: &[u8; BYTES_PER_FRAME]) -> [i32; 2] {
    [0, 3].map(|at| i32::from_le_bytes([0, frame[at], frame[at + 1], frame[at + 2]]) >> 8)
}

#[test]
fn an_export_matches_live_playback_sample_for_sample_and_holds_the_ceiling() {
    let (project, waves) = (main_song(&[BOX]), main_waves());
    let bytes = support::bounce(&project, &waves, (0, EXPORT_BEATS * TICKS_PER_BEAT), Tail::Cut).expect("wanted the song exported");
    let file = bytes[HEADER..].as_chunks::<BYTES_PER_FRAME>().0;
    let live = heard_for(&project, &waves, SAMPLE_RATE, &EVEN, file.len());
    let mut written = Wav::new(file.len());
    written.append(&live[0], &live[1]);
    let written = written.finish();
    let parted: Vec<(usize, [i32; 2], [i32; 2])> = written[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.iter().zip(file).enumerate().filter(|(_, (live, exported))| live != exported).map(|(frame, (live, exported))| (frame, steps(live), steps(exported))).collect();
    assert!(parted.is_empty(), "wanted the export to match live playback written the same way, sample for sample; {} of {} frames apart, the first as (frame, live, exported) {:?}", parted.len(), file.len(), &parted[..parted.len().min(4)]);
    let most = (BOX.gain() * SCALE_24).round() as i32;
    let over = inside(BOX, SAMPLE_RATE).find_map(|frame| steps(&file[frame]).into_iter().enumerate().find(|(_, step)| step.abs() > most).map(|(channel, step)| (frame, channel, step)));
    assert!(over.is_none(), "wanted the exported box under its ceiling of {most} steps of the 24-bit file, got (frame, channel, steps) {over:?}");
}

#[test]
fn ragged_buffers_play_a_box_exactly_as_even_buffers() {
    let (project, waves) = (main_song(&[BOX]), main_waves());
    let ragged = heard(&project, &waves, SAMPLE_RATE, &RAGGED);
    let even = heard(&project, &waves, SAMPLE_RATE, &EVEN);
    let apart = channels_apart(&ragged, &even);
    assert_eq!(apart, [None, None], "wanted ragged buffers of {RAGGED:?} frames to play the boxed clip sample for sample as buffers of {BLOCK}, got the first frames apart (left, right) {apart:?}");
}

#[test]
fn a_box_holds_its_ceiling_at_44_1_khz_output() {
    holds_at(CD_RATE);
}

#[test]
fn a_box_holds_its_ceiling_at_48_khz_output() {
    holds_at(SAMPLE_RATE);
}

#[test]
fn a_box_holds_its_ceiling_at_96_khz_output() {
    holds_at(HIGH_RATE);
}

fn reread(project: &Project) -> Project {
    Project::from_json(&json::parse(&project.to_json().write()).expect("wanted the written song to parse")).expect("wanted the written song to read")
}

fn ceilings_of(project: &Project, clip: usize) -> Vec<Ceiling> {
    project.tracks[0].clips[clip].file.as_ref().map(|file| file.ceilings.clone()).expect("wanted the clip to keep its file")
}

fn stretch(json: &Json) -> (Option<f64>, Option<f64>, Option<f64>) {
    let at = |key: &str| json.get(key).and_then(Json::as_f64);
    (at("fromSeconds"), at("toSeconds"), at("levelDb"))
}

#[test]
fn a_song_saves_its_boxes_and_reads_them_back_sounding_the_same() {
    let project = main_song(&[BOX, LOWER]);
    let document = project.to_json();
    let saved: Vec<(Option<f64>, Option<f64>, Option<f64>)> = document.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks[0].get("clips")).and_then(Json::as_array).and_then(|clips| clips[0].get("wave")).and_then(|wave| wave.get("ceilings")).and_then(Json::as_array).map(|list| list.iter().map(stretch).collect()).unwrap_or_default();
    let wanted: Vec<(Option<f64>, Option<f64>, Option<f64>)> = [BOX, LOWER].iter().map(|ceiling| (Some(ceiling.from), Some(ceiling.to), Some(ceiling.level))).collect();
    assert_eq!(saved, wanted, "wanted the wave saved with ceilings of fromSeconds, toSeconds and levelDb, got {}", document.write());
    let read = reread(&project);
    assert_eq!(ceilings_of(&read, 0), vec![BOX, LOWER], "wanted both boxes read back as saved");
    let waves = main_waves();
    let apart = channels_apart(&heard(&read, &waves, SAMPLE_RATE, &EVEN), &heard(&project, &waves, SAMPLE_RATE, &EVEN));
    assert_eq!(apart, [None, None], "wanted the reread song to play sample for sample as before, got the first frames apart {apart:?}");
    let plain = main_song(&[]).to_json().write();
    assert!(!plain.contains("ceilings"), "wanted a wave with no box saved without the key, got {plain}");
}

#[test]
fn a_song_reads_boxes_by_start_with_levels_held_from_minus_60_to_0_db_and_boxes_under_10_ms_dropped() {
    let boxed = |from: f64, to: f64, level: f64| format!(r#"{{"fromSeconds":{from},"toSeconds":{to},"levelDb":{level}}}"#);
    let list = [boxed(2.0, 2.5, -3.0), boxed(0.5, 1.0, TOO_LOW_DB), boxed(1.0, 1.0 + TOO_SHORT_SECONDS, -6.0), boxed(3.0, 3.5, TOO_HIGH_DB)].join(",");
    let text = format!(r#"{{"kind":"project","tracks":[{{"kind":"audio","clips":[{{"startBeat":0,"lengthBeats":{CLIP_BEATS},"wave":{{"name":"{NAME}","ceilings":[{list}]}}}}]}}]}}"#);
    let read = Project::from_json(&json::parse(&text).expect("wanted the song to parse")).expect("wanted the song to open");
    let wanted = vec![Ceiling { from: 0.5, to: 1.0, level: Ceiling::FLOOR }, Ceiling { from: 2.0, to: 2.5, level: -3.0 }, Ceiling { from: 3.0, to: 3.5, level: 0.0 }];
    assert_eq!(ceilings_of(&read, 0), wanted, "wanted the boxes sorted by start, {TOO_LOW_DB} dB held at {} dB, {TOO_HIGH_DB} dB at 0 dB and the box of {TOO_SHORT_SECONDS} s dropped", Ceiling::FLOOR);
}

fn heard_until(clip: &Clip) -> Option<f64> {
    clip.file.as_ref().map(|file| file.entry() + f64::from(clip.length) / f64::from(TICKS_PER_BEAT) * 60.0 / DEFAULT_BPM)
}

#[test]
fn a_matched_clip_takes_the_boxes_as_far_into_its_own_sound() {
    let mut like = Clip::audio(0, 2 * TICKS_PER_BEAT, String::from(NAME), String::from(NAME));
    let mut later = Clip::audio(4 * TICKS_PER_BEAT, 2 * TICKS_PER_BEAT, String::from(NAME), String::from(NAME));
    if let (Some(model), Some(other)) = (&mut like.file, &mut later.file) {
        (model.head, model.ceilings, other.head) = (0.5, vec![Ceiling { from: 0.6, to: 0.7, level: -6.0 }, Ceiling { from: 0.8, to: 0.9, level: -12.0 }], 1.25);
    }
    let matched = later.matched(&like, heard_until).expect("wanted the matched clip to keep its file");
    let by = 1.25 - 0.5;
    let wanted = [(0.6 + by, 0.7 + by, -6.0), (0.8 + by, 0.9 + by, -12.0)];
    let got: Vec<(f64, f64, f64)> = matched.ceilings.iter().map(|ceiling| (ceiling.from, ceiling.to, ceiling.level)).collect();
    let alike = got.len() == wanted.len() && got.iter().zip(wanted).all(|(got, wanted)| (got.0 - wanted.0).abs() < ROUNDED && (got.1 - wanted.1).abs() < ROUNDED && got.2 == wanted.2);
    assert!(alike, "wanted the boxes laid as far into the matched clip's sound as into the model's, {wanted:?}, got {got:?}");
}

fn session(project: &Project, extra: &str) -> String {
    format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"beat_w\":120,\"origins\":[{{\"name\":\"{NAME}\",\"from\":\"{PATH}\"}}]{extra}}}", project.to_json().write())
}

fn app_with(project: &Project, extra: &str) -> App {
    let mut app = resumed_reading(&session(project, extra), &pops().wav());
    painted(&mut app);
    app
}

fn press(app: &mut App, rect: Rect) {
    let (x, y) = centre(rect);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
}

fn command(app: &mut App, letter: char) {
    app.event(Event::Key { key: Key::Char(letter), shift: false, command: true, repeat: false });
}

fn saved(app: &mut App) -> (Project, Vec<Arc<Wave>>, Json) {
    command(app, 's');
    let text = app
        .take_requests()
        .into_iter()
        .find_map(|request| match request {
            Request::Write { json, .. } | Request::SaveAs { json, .. } => Some(json),
            _ => None,
        })
        .expect("wanted the song offered for saving after Cmd+S");
    let document = json::parse(&text).expect("wanted the saved song to parse");
    let project = Project::from_json(&document).expect("wanted the saved song to read");
    let waves = document.get("waves").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(Wave::from_json).map(Arc::new).collect();
    (project, waves, document)
}

fn pooled(waves: &[Arc<Wave>], name: &str) -> Arc<Wave> {
    waves.iter().find(|wave| wave.name == name).cloned().unwrap_or_else(|| panic!("wanted {name} in the saved song's waves, found {:?}", waves.iter().map(|wave| wave.name.clone()).collect::<Vec<String>>()))
}

fn baked_over(wave: &Wave, frames: Range<usize>, ceiling: Ceiling) -> Option<(usize, usize, i16)> {
    let most = (ceiling.gain() * FULL_SCALE).round() as i32;
    frames.into_iter().find_map(|frame| (0..wave.channels).find(|&channel| i32::from(wav::quantized(wave.samples[frame * wave.channels + channel])).abs() > most).map(|channel| (frame, channel, wav::quantized(wave.samples[frame * wave.channels + channel]))))
}

fn word_cells(app: &mut App, body: Rect) -> [Rect; 4] {
    let fills = painted(app);
    let below = body.y + body.h;
    let mut tops: Vec<(i32, i32)> = fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == CELL && fill.rect.h == FRAME && fill.rect.y > below && fill.rect.y < below + 4 * CELL).map(|fill| (fill.rect.y, fill.rect.x)).collect();
    tops.sort_unstable();
    tops.dedup();
    let mut rows: Vec<i32> = tops.iter().map(|&(y, _)| y).collect();
    rows.dedup();
    for y in rows {
        let xs: Vec<i32> = tops.iter().filter(|&&(row, _)| row == y).map(|&(_, x)| x).collect();
        if let [.., a, b, c, d] = xs[..]
            && b - a == PITCH
            && c - b == PITCH
            && d - c == PITCH
        {
            return [a, b, c, d].map(|x| Rect::new(x, y, CELL, CELL));
        }
    }
    panic!("wanted the LOOP, REV, SAVE and ALL cells side by side under the wave, found cell tops {tops:?}");
}

fn saved_by_save(app: &mut App, save: Rect) -> Wave {
    app.take_requests();
    press(app, save);
    let bytes = app.take_requests().into_iter().find_map(|request| if let Request::Wave { bytes, .. } = request { Some(bytes) } else { None }).expect("wanted SAVE to hand over the clip as a wave");
    Wave::parse(String::from(NAME), String::new(), &bytes).expect("wanted the saved wave to read")
}

#[test]
fn save_writes_the_clip_with_its_box_in_the_sound_as_it_plays() {
    let (project, waves) = (main_song(&[BOX]), main_waves());
    let mut app = app_with(&project, WAVE_SHOWN);
    let body = wave_body(&painted(&mut app));
    let [_, _, save, _] = word_cells(&mut app, body);
    let wave = saved_by_save(&mut app, save);
    assert_eq!(wave.frames(), frames(FILE_SECONDS), "wanted the saved wave as long as the clip");
    let over = baked_over(&wave, inside(BOX, SAMPLE_RATE), BOX);
    assert!(over.is_none(), "wanted the saved wave under the box's ceiling inside it, got (frame, channel, sample) {over:?}");
    let live = heard(&project, &waves, SAMPLE_RATE, &EVEN);
    let worst = (EDGE..wave.frames() - EDGE).flat_map(|frame| (0..2).map(move |channel| (frame, channel))).map(|(frame, channel)| (frame, channel, (i32::from(wav::quantized(wave.samples[frame * 2 + channel])) - i32::from(wav::quantized(live[channel][frame]))).abs())).max_by_key(|&(_, _, apart)| apart);
    assert!(worst.is_none_or(|(_, _, apart)| apart <= 1), "wanted the saved wave within one 16-bit step of the clip as it plays, got (frame, channel, steps apart) {worst:?}");
}

#[test]
fn reverse_bakes_the_box_into_the_sound_turned_back_to_front() {
    let project = main_song(&[BOX]);
    let mut app = app_with(&project, WAVE_SHOWN);
    let body = wave_body(&painted(&mut app));
    let [_, reverse, save, _] = word_cells(&mut app, body);
    let forward = saved_by_save(&mut app, save);
    press(&mut app, reverse);
    let (reversed, waves, _) = saved(&mut app);
    let file = reversed.tracks[0].clips[0].file.clone().expect("wanted the reversed clip to keep a file");
    assert!(file.name == REVERSED && file.ceilings.is_empty(), "wanted the clip on a file of its own, {REVERSED}, with the box baked in and none left on it, got {} with {:?}", file.name, file.ceilings);
    let wave = pooled(&waves, REVERSED);
    let backwards: Vec<f32> = forward.samples.chunks(forward.channels).rev().flatten().copied().collect();
    assert!(wave.samples == backwards, "wanted the reversed file to hold exactly the clip SAVE writes, boxed, back to front");
    let mirrored = Ceiling { from: FILE_SECONDS - BOX.to, to: FILE_SECONDS - BOX.from, ..BOX };
    let over = baked_over(&wave, inside(mirrored, SAMPLE_RATE), BOX);
    assert!(over.is_none(), "wanted the reversed sound under the ceiling where the box lands back to front, got (frame, channel, sample) {over:?}");
}

#[test]
fn command_j_consolidates_a_boxed_clip_onto_a_file_that_plays_as_it_did() {
    let (project, waves) = (main_song(&[BOX]), main_waves());
    let before = heard(&project, &waves, SAMPLE_RATE, &EVEN);
    let mut app = app_with(&project, "");
    let clip = clip_block(&painted(&mut app));
    press(&mut app, clip);
    command(&mut app, 'j');
    let (cut, waves, _) = saved(&mut app);
    let file = cut.tracks[0].clips[0].file.clone().expect("wanted the consolidated clip to keep a file");
    assert!(file.name == CUT && file.ceilings.is_empty(), "wanted the clip on {CUT} with its box baked into the sound, got {} with {:?}", file.name, file.ceilings);
    let over = baked_over(&pooled(&waves, CUT), inside(BOX, SAMPLE_RATE), BOX);
    assert!(over.is_none(), "wanted the consolidated file under the ceiling inside the box, got (frame, channel, sample) {over:?}");
    let after = heard(&cut, &waves, SAMPLE_RATE, &EVEN);
    let worst = (0..2).map(|channel| support::worst_delta(&before[channel][EDGE..before[channel].len() - EDGE], &after[channel][EDGE..after[channel].len() - EDGE])).fold(0.0f32, f32::max);
    assert!(worst <= STEP, "wanted the consolidated clip to play as the boxed clip did, within a 16-bit step, got a sample off by {worst}");
}

#[test]
fn a_clip_bounced_alone_carries_its_box_in_the_sound() {
    let (project, waves) = (main_song(&[BOX]), main_waves());
    let (wave, lowered) = audio::bounce(String::from("kept"), &project.tracks[0].clips, &waves, DEFAULT_BPM, 0, CLIP_BEATS * TICKS_PER_BEAT).expect("wanted the clip bounced");
    assert_eq!((wave.frames(), lowered), (frames(FILE_SECONDS), 0.0), "wanted the bounce as long as the clip and not lowered");
    let over = baked_over(&wave, inside(BOX, SAMPLE_RATE), BOX);
    assert!(over.is_none(), "wanted the bounce under the box's ceiling inside it, got (frame, channel, sample) {over:?}");
    let loud = baked_over(&wave, frames(LOUD_OUTSIDE)..frames(LOUD_OUTSIDE) + 1, BOX);
    assert!(loud.is_some(), "wanted the pop past the box left louder than its ceiling in the bounce");
}

fn rail_wash(fills: &[Fill]) -> Option<Rect> {
    fills.iter().find(|fill| fill.tone == Tone::Ink375 && fill.rect.y < RAIL && fill.rect.h >= 30).map(|fill| fill.rect)
}

fn buttons(app: &mut App, height: i32) -> Vec<Rect> {
    let mut found: Vec<Rect> = Vec::new();
    for x in (0..RAIL_W).step_by(RAIL_STEP) {
        app.event(Event::Move { x, y: RAIL / 2 });
        if let Some(rect) = rail_wash(app.draw(RAIL_W, height))
            && found.last() != Some(&rect)
        {
            found.push(rect);
        }
    }
    found
}

fn extra_buttons(app: &mut App, usual: &[Rect], height: i32) -> Vec<Rect> {
    buttons(app, height).into_iter().filter(|rect| !usual.contains(rect)).collect()
}

fn landed(app: &mut App, done: impl Fn(&Project) -> bool) -> Project {
    let started = Instant::now();
    loop {
        app.tick(TICK);
        let remembered = app.take_requests().into_iter().filter_map(|request| if let Request::Remember { json } = request { Some(json) } else { None }).next_back();
        let project = remembered.and_then(|text| json::parse(&text)).and_then(|session| session.get("project").and_then(Project::from_json));
        if let Some(project) = project.filter(|project| done(project)) {
            return project;
        }
        assert!(started.elapsed() < PATIENCE, "wanted the render landed within {PATIENCE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_master_bounce_carries_the_box_in_the_sound() {
    let project = main_song(&[BOX]);
    let usual = buttons(&mut app_with(&project, ""), HEIGHT);
    let mut app = app_with(&project, LOOPED);
    let extra = extra_buttons(&mut app, &usual, HEIGHT);
    let cell = extra.iter().min_by_key(|rect| rect.x).copied().unwrap_or_else(|| panic!("wanted the BOUNCE cell beyond the usual buttons with a loop set, found {extra:?}"));
    press(&mut app, cell);
    landed(&mut app, |landed| landed.tracks.len() > project.tracks.len());
    let (_, waves, _) = saved(&mut app);
    let wave = pooled(&waves, BOUNCED);
    let over = baked_over(&wave, inside(BOX, SAMPLE_RATE), BOX);
    assert!(over.is_none(), "wanted the bounced master under the box's ceiling inside it, got (frame, channel, sample) {over:?}");
    let loud = baked_over(&wave, frames(LOUD_OUTSIDE)..frames(LOUD_OUTSIDE) + 1, BOX);
    assert!(loud.is_some(), "wanted the pop past the box left louder than its ceiling in the bounce");
}

#[test]
fn flattening_the_track_carries_the_box_in_the_sound() {
    let project = main_song(&[BOX]);
    let mut empty = project.clone();
    empty.tracks[0].clips.clear();
    let mut unheld = resumed_reading(&session(&empty, ""), &pops().wav());
    unheld.draw(WIDTH, TALL);
    let usual = buttons(&mut unheld, TALL);
    let mut app = resumed_reading(&session(&project, ""), &pops().wav());
    app.draw(WIDTH, TALL);
    let extra = extra_buttons(&mut app, &usual, TALL);
    let cell = extra.iter().max_by_key(|rect| rect.x).copied().unwrap_or_else(|| panic!("wanted the FLATTEN cell beyond the buttons of a song with no clip, with the track holding the clip picked, found {extra:?}"));
    press(&mut app, cell);
    landed(&mut app, |landed| landed.tracks[0].clips.first().and_then(|clip| clip.file.as_ref()).is_some_and(|file| file.name == FLATTENED));
    let (_, waves, _) = saved(&mut app);
    let wave = pooled(&waves, FLATTENED);
    let over = baked_over(&wave, inside(BOX, SAMPLE_RATE), BOX);
    assert!(over.is_none(), "wanted the flattened track under the box's ceiling inside it, got (frame, channel, sample) {over:?}");
    let loud = baked_over(&wave, frames(LOUD_OUTSIDE)..frames(LOUD_OUTSIDE) + 1, BOX);
    assert!(loud.is_some(), "wanted the pop past the box left louder than its ceiling in the flattened track");
}

fn boxed_json(ceiling: Ceiling) -> String {
    format!(r#"{{"fromSeconds":{},"toSeconds":{},"levelDb":{}}}"#, ceiling.from, ceiling.to, ceiling.level)
}

fn write_ceilings(app: &mut App, ceilings: &[Ceiling]) -> String {
    let list: Vec<String> = ceilings.iter().copied().map(boxed_json).collect();
    let reply = call(app, "write", &format!(r#"{{"path":"{CEILINGS}","value":[{}]}}"#, list.join(",")));
    assert!(!reply.failed, "wanted the boxes written, got {}", reply.text);
    reply.text
}

fn read_ceilings(app: &mut App, wave: &str) -> Vec<(f64, f64, f64)> {
    let reply = call(app, "read", &format!(r#"{{"path":"{wave}"}}"#));
    let wave = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted the wave read, got {}", reply.text));
    wave.get("ceilings").and_then(Json::as_array).map(|list| list.iter().filter_map(|item| match stretch(item) {
        (Some(from), Some(to), Some(level)) => Some((from, to, level)),
        _ => None,
    }).collect()).unwrap_or_default()
}

fn listed_under<'a>(reply: &'a str, heading: &str) -> Vec<&'a str> {
    reply.lines().skip_while(|line| !line.starts_with(heading)).skip(1).take_while(|line| line.starts_with(' ')).map(str::trim).collect()
}

fn kept_differently(reply: &str) -> Vec<&str> {
    listed_under(reply, KEPT_DIFFERENTLY)
}

#[test]
fn an_agent_writes_boxes_and_reads_them_back() {
    let mut app = app_with(&song(bare(&[])), "");
    let reply = write_ceilings(&mut app, &[BOX, LOWER]);
    assert!(kept_differently(&reply).is_empty(), "wanted two boxes in range, in order, kept as sent, got {reply}");
    let wanted: Vec<(f64, f64, f64)> = [BOX, LOWER].iter().map(|ceiling| (ceiling.from, ceiling.to, ceiling.level)).collect();
    assert_eq!(read_ceilings(&mut app, WAVE), wanted, "wanted the boxes read back as written");
}

#[test]
fn boxes_an_agent_writes_out_of_order_are_kept_sorted_by_start_and_the_reply_says_so() {
    let mut app = app_with(&song(bare(&[])), "");
    let reply = write_ceilings(&mut app, &[LOWER, BOX]);
    let wanted: Vec<(f64, f64, f64)> = [BOX, LOWER].iter().map(|ceiling| (ceiling.from, ceiling.to, ceiling.level)).collect();
    assert_eq!(read_ceilings(&mut app, WAVE), wanted, "wanted the boxes read back sorted by start");
    let moved = format!("{CEILINGS}: ceilings written 0, 1 sit at 1, 0");
    assert!(listed_under(&reply, LANDED_ELSEWHERE).iter().any(|line| line.starts_with(&moved)), "wanted the reply to say the boxes were kept in another order, {moved}, got {reply}");
    assert!(kept_differently(&reply).iter().all(|line| !line.starts_with(CEILINGS)), "wanted no box told as kept differently when each was kept as sent, only sorted, got {reply}");
}

#[test]
fn an_agent_writing_a_level_past_minus_60_or_0_db_has_it_held_there_and_is_told() {
    let mut app = app_with(&song(bare(&[])), "");
    let reply = write_ceilings(&mut app, &[Ceiling { level: TOO_LOW_DB, ..BOX }, Ceiling { level: TOO_HIGH_DB, ..LOWER }]);
    assert_eq!(read_ceilings(&mut app, WAVE), vec![(BOX.from, BOX.to, Ceiling::FLOOR), (LOWER.from, LOWER.to, 0.0)], "wanted {TOO_LOW_DB} dB held at {} dB and {TOO_HIGH_DB} dB at 0 dB, as the manual's range says", Ceiling::FLOOR);
    let told = kept_differently(&reply);
    let said = |index: usize| told.iter().any(|line| line.starts_with(&format!("{CEILINGS}/{index}/levelDb")));
    assert!(said(0) && said(1), "wanted the reply to say both levels were kept differently, got {reply}");
}

#[test]
fn an_agent_writing_a_box_under_10_ms_has_it_refused_or_dropped_and_is_told() {
    let mut app = app_with(&song(bare(&[])), "");
    let short = Ceiling { from: BOX.from, to: BOX.from + TOO_SHORT_SECONDS, level: BOX.level };
    let reply = call(&mut app, "write", &format!(r#"{{"path":"{CEILINGS}","value":[{}]}}"#, boxed_json(short)));
    assert!(read_ceilings(&mut app, WAVE).is_empty(), "wanted a box of {TOO_SHORT_SECONDS} s, under the manual's 0.01 s, never kept, got {}", reply.text);
    assert!(reply.failed || kept_differently(&reply.text).iter().any(|line| line.starts_with(CEILINGS)), "wanted the reply to refuse the short box or say it was not kept, got {}", reply.text);
}

#[test]
fn a_box_an_agent_writes_holds_the_sound_under_its_ceiling() {
    let mut app = app_with(&main_song(&[]), "");
    write_ceilings(&mut app, &[BOX]);
    let (project, waves, _) = saved(&mut app);
    assert_eq!(ceilings_of(&project, 0), vec![BOX], "wanted the written box in the saved song");
    let boxed = heard(&project, &waves, SAMPLE_RATE, &EVEN);
    if let Some(over) = loudest_over(&boxed, inside(BOX, SAMPLE_RATE), |_| BOX.gain() as f32) {
        panic!("wanted the box an agent wrote to hold the clip under its ceiling; {}", over.said(SAMPLE_RATE));
    }
}

fn strikes() -> Wave {
    let mut pcm = vec![0i16; frames(FILE_SECONDS)];
    for second in STRUCK_SECONDS {
        for at in 0..STRIKE_FRAMES {
            pcm[frames(second) + at] = (STRIKE_PEAK * (TAU * STRIKE_HZ * at as f64 / SAMPLE_RATE).sin()).round() as i16;
        }
    }
    Wave::sound(String::from(STRIKES), SAMPLE_RATE, 1, Depth::Pcm16, pcm16(pcm))
}

fn strike(beat: i32, beats: i32, head: f64) -> Clip {
    let mut clip = Clip::audio(beat * TICKS_PER_BEAT, beats * TICKS_PER_BEAT, String::from(STRIKES), String::from(STRIKES));
    if let Some(file) = &mut clip.file {
        file.head = head;
    }
    clip
}

#[test]
fn match_gives_the_boxes_to_every_clip_that_sounds_alike_as_far_into_its_own_sound() {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0] = Track::audio();
    project.tracks[0].clips = vec![strike(0, 1, STRUCK_SECONDS[0]), strike(1, 1, STRUCK_SECONDS[1]), strike(2, 6, STRUCK_SECONDS[0])];
    let mut document = project.to_json();
    if let Json::Object(fields) = &mut document {
        fields.push((String::from("waves"), Json::Array(vec![strikes().to_json()])));
    }
    let mut app = App::new();
    app.draw(WIDTH, HEIGHT);
    let opened = app.opened(String::from(SONG), Some(&document.write()), None);
    assert_eq!(opened, Opened::Project, "wanted the song of three strikes to open, got {opened:?}");
    app.take_requests();
    let reply = call(&mut app, "write", &format!(r#"{{"path":"{CEILINGS}","value":[{}]}}"#, boxed_json(STRUCK_BOX)));
    assert!(!reply.failed, "wanted the box written, got {}", reply.text);
    let reply = call(&mut app, "write", &format!(r#"{{"path":"{CLIP}","match":true}}"#));
    assert!(!reply.failed, "wanted the match taken, got {}", reply.text);
    let by = STRUCK_SECONDS[1] - STRUCK_SECONDS[0];
    let alike = read_ceilings(&mut app, "tracks/0/clips/1/wave");
    let laid = matches!(alike.as_slice(), [(from, to, level)] if (from - (STRUCK_BOX.from + by)).abs() < ROUNDED && (to - (STRUCK_BOX.to + by)).abs() < ROUNDED && *level == STRUCK_BOX.level);
    assert!(laid, "wanted the alike clip to take the box {by} s later in the file, as far into its own strike, got {alike:?}");
    assert!(read_ceilings(&mut app, "tracks/0/clips/2/wave").is_empty(), "wanted the long clip, not alike, left without a box");
}
