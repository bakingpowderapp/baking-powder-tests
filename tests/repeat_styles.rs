use bp::division::Division;
use bp::fx::params::{Repeat, RepeatStyle};
use std::f64::consts::TAU;
use support::SAMPLE_RATE;
use support::repeat::{Deck, SETTLED, at, dry_off, pass_off, ramp, silent_off, steady};

const BEATS: f64 = 8.0;
const START: f64 = 3.0;
const SIXTEENTH: f64 = 0.25;
const SLICE_FRAMES: f64 = 6_000.0;
const FINEST: f64 = 1.0 / 32.0;
const DROP_DEPTH: f64 = 0.65;
const FADE_STEPS: std::ops::Range<f32> = 0.6..0.8;
const QUIET: f32 = 0.25;
const TONE: f64 = 0.02;
const LOW_HZ: f64 = 200.0;
const HIGH_HZ: f64 = 6_000.0;
const DARKER_BY: f64 = 0.9;

fn rolled(repeat: Repeat) -> (Vec<f32>, Vec<f32>) {
    let input = ramp(BEATS);
    let out = Deck::new(repeat).play(&input);
    (input, out)
}

fn styled(style: RepeatStyle) -> Repeat {
    Repeat { style, ..Repeat::DEFAULT }
}

fn replays(out: &[f32], pass: (f64, f64), slice: f64) -> Option<String> {
    pass_off(out, at(pass.0), at(pass.1), at(slice) as f64, 1.0)
}

fn sixteenth(pass: u32) -> (f64, f64) {
    (START + SIXTEENTH * f64::from(pass), START + SIXTEENTH * f64::from(pass + 1))
}

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|sample| f64::from(*sample).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

fn tone(hz: f64) -> Vec<f32> {
    (0..at(BEATS)).map(|frame| (TONE * (TAU * hz * frame as f64 / SAMPLE_RATE).sin()) as f32).collect()
}

fn settled(out: &[f32], pass: u32) -> &[f32] {
    let (from, until) = sixteenth(pass);
    &out[at(from) + SETTLED..at(until)]
}

#[test]
fn a_stutter_plays_the_slice_from_its_start_at_full_level_on_every_pass() {
    let (_, out) = rolled(styled(RepeatStyle::Stutter));
    let faults: Vec<String> = (1..4).filter_map(|pass| replays(&out, sixteenth(pass), START)).collect();
    assert!(faults.is_empty(), "wanted three flat repeats of the roll's first sixteenth, got {faults:#?}");
}

#[test]
fn a_chop_mutes_every_other_repeat_from_the_first() {
    let (_, out) = rolled(styled(RepeatStyle::Chop));
    let (first, second, third) = (sixteenth(1), sixteenth(2), sixteenth(3));
    let faults: Vec<String> = [silent_off(&out, at(first.0), at(first.1)), replays(&out, second, START), silent_off(&out, at(third.0), at(third.1))].into_iter().flatten().collect();
    assert!(faults.is_empty(), "wanted the first and third repeats silent and the second the slice at full level, got {faults:#?}");
}

#[test]
fn a_chop_keeps_its_gaps_at_a_finer_rate() {
    let (_, out) = rolled(Repeat { rate: Division::ThirtySecond, ..styled(RepeatStyle::Chop) });
    let pass = |turn: u32| (START + SIXTEENTH / 2.0 * f64::from(turn), START + SIXTEENTH / 2.0 * f64::from(turn + 1));
    let faults: Vec<String> = (1..8).filter_map(|turn| if turn % 2 == 1 { silent_off(&out, at(pass(turn).0), at(pass(turn).1)) } else { replays(&out, pass(turn), START) }).collect();
    assert!(faults.is_empty(), "wanted the odd repeats silent and the even ones sounding through a roll of eight passes, got {faults:#?}");
}

#[test]
fn a_reverse_plays_the_slice_backwards_from_its_end() {
    let (_, out) = rolled(styled(RepeatStyle::Reverse));
    let faults: Vec<String> = (1..4).filter_map(|pass| pass_off(&out, at(sixteenth(pass).0), at(sixteenth(pass).1), at(START) as f64 + SLICE_FRAMES - 1.0, -1.0)).collect();
    assert!(faults.is_empty(), "wanted each repeat to run from the slice's last frame back to its first, got {faults:#?}");
}

#[test]
fn a_build_halves_its_slice_each_quarter_of_the_roll() {
    let (input, out) = rolled(styled(RepeatStyle::Build));
    let mut faults: Vec<String> = dry_off(&out, &input, 0, at(START + SIXTEENTH) - 1).into_iter().collect();
    for quarter in 1..4u32 {
        let (from, slice) = (START + SIXTEENTH * f64::from(quarter), SIXTEENTH / f64::from(1 << quarter));
        faults.extend((0..1 << quarter).filter_map(|pass| replays(&out, (from + slice * f64::from(pass), from + slice * f64::from(pass + 1)), START)));
    }
    assert!(faults.is_empty(), "wanted the first quarter live, then the slice's start played twice, four times and eight times in the quarters after, got {faults:#?}");
}

#[test]
fn a_build_stops_halving_at_a_hundred_and_twenty_eighth_note() {
    let (_, out) = rolled(Repeat { rate: Division::ThirtySecond, ..styled(RepeatStyle::Build) });
    let last_quarter = START + 3.0 * SIXTEENTH;
    let faults: Vec<String> = (0..8).filter_map(|pass| replays(&out, (last_quarter + FINEST * f64::from(pass), last_quarter + FINEST * f64::from(pass + 1)), START)).collect();
    assert!(faults.is_empty(), "wanted the last quarter of a Build begun at 1/32 to hold at eight passes of a thirty-second of a beat, not sixteen of half that, got {faults:#?}");
}

#[test]
fn a_long_build_keeps_its_four_stages() {
    let (input, out) = rolled(Repeat { every: Division::Bar, length: Division::Bar, rate: Division::Quarter, ..styled(RepeatStyle::Build) });
    let mut faults: Vec<String> = dry_off(&out, &input, 0, at(1.0) - 1).into_iter().collect();
    for stage in 1..4u32 {
        let slice = 1.0 / f64::from(1 << stage);
        faults.extend((0..1 << stage).filter_map(|pass| replays(&out, (f64::from(stage) + slice * f64::from(pass), f64::from(stage) + slice * f64::from(pass + 1)), 0.0)));
    }
    assert!(faults.is_empty(), "wanted a bar-long Build at 1/4 to play the bar's first beat live, then that beat's start in eighths, sixteenths and thirty-seconds a beat each, got {faults:#?}");
}

#[test]
fn a_drop_slows_each_repeat_by_how_far_through_the_roll_it_starts() {
    let (start, length, slice) = (2.0, 2.0, 0.5);
    let (input, out) = rolled(Repeat { length: Division::Half, rate: Division::Eighth, ..styled(RepeatStyle::Drop) });
    let mut faults: Vec<String> = dry_off(&out, &input, 0, at(start + slice) - 1).into_iter().collect();
    let (mut from, mut rates) = (start + slice, Vec::new());
    while from < start + length {
        let rate = 1.0 - DROP_DEPTH * (from - start) / length;
        let until = (from + slice / rate).min(start + length);
        faults.extend(pass_off(&out, at(from), at(until), at(start) as f64, rate));
        rates.push(rate);
        from = until;
    }
    assert_eq!(rates.len(), 3, "wanted a two-beat Drop at 1/8 to fit three repeats, each longer than the last, got rates {rates:?}");
    assert!(faults.is_empty(), "wanted each repeat to play the slice from its start at 1 less 0.65 of the roll gone by, so lower and longer each time and the last cut at the roll's end, got {faults:#?}");
}

#[test]
fn a_fade_plays_each_repeat_quieter_than_the_one_before() {
    for level in [QUIET, 1.0] {
        let out = Deck::new(styled(RepeatStyle::Fade)).play(&steady(BEATS, level));
        let levels: Vec<f32> = (1..4).map(|pass| out[at(sixteenth(pass).1) - 1]).collect();
        for pair in levels.windows(2) {
            assert!(FADE_STEPS.contains(&(pair[1] / pair[0])), "wanted each repeat of a steady {level} around three decibels under the one before, got levels {levels:?}");
        }
    }
}

#[test]
fn a_fade_darkens_each_repeat_more_than_the_last() {
    let (low, high) = (Deck::new(styled(RepeatStyle::Fade)).play(&tone(LOW_HZ)), Deck::new(styled(RepeatStyle::Fade)).play(&tone(HIGH_HZ)));
    let bright: Vec<f64> = (0..4).map(|pass| rms(settled(&high, pass)) / rms(settled(&low, pass))).collect();
    assert!((bright[0] - 1.0).abs() < 0.01, "wanted the live pass to carry {HIGH_HZ} Hz as loud as {LOW_HZ} Hz, got a share of {:.3}", bright[0]);
    for pair in bright.windows(2) {
        assert!(pair[1] < pair[0] * DARKER_BY, "wanted each repeat to lose more of {HIGH_HZ} Hz against {LOW_HZ} Hz than the one before, got shares {bright:.3?}");
    }
}

#[test]
fn only_fade_changes_the_level_of_a_repeat() {
    for style in [RepeatStyle::Stutter, RepeatStyle::Build, RepeatStyle::Drop, RepeatStyle::Reverse] {
        let out = Deck::new(styled(style)).play(&steady(BEATS, QUIET));
        let worst = out.iter().map(|sample| (sample - QUIET).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-4, "wanted {style:?} to hold a steady input at its own level through the whole roll, got a sample {worst:e} away");
    }
}
