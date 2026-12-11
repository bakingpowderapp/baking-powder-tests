use bp::division::Division;
use bp::fx::params::{Repeat, RepeatStyle};
use support::repeat::{Deck, SETTLED, at, dry_off, pass_off, ramp};

const BEATS: f64 = 8.0;
const BARS: [f64; 2] = [0.0, 4.0];
const SIXTEENTH: f64 = 0.25;
const THIRD: f64 = 1.0 / 3.0;

fn rolled(repeat: Repeat) -> (Vec<f32>, Vec<f32>) {
    let input = ramp(BEATS);
    let out = Deck::new(repeat).play(&input);
    (input, out)
}

fn replays(out: &[f32], pass: (f64, f64), slice: f64) -> Option<String> {
    pass_off(out, at(pass.0), at(pass.1), at(slice) as f64, 1.0)
}

fn untouched(out: &[f32], input: &[f32], from: Option<f64>, until: f64) -> Option<String> {
    dry_off(out, input, from.map_or(0, |beat| at(beat) + SETTLED), at(until) - 1)
}

#[test]
fn at_rest_a_roll_stutters_the_last_beat_of_every_bar_in_sixteenths() {
    let (input, out) = rolled(Repeat::DEFAULT);
    let mut faults = Vec::new();
    for bar in BARS {
        let start = bar + 3.0;
        faults.extend(untouched(&out, &input, (bar > 0.0).then_some(bar), start + SIXTEENTH));
        faults.extend((1..4).filter_map(|pass| replays(&out, (start + SIXTEENTH * f64::from(pass), start + SIXTEENTH * f64::from(pass + 1)), start)));
    }
    assert!(faults.is_empty(), "wanted each bar dry for three beats, its fourth beat's first sixteenth live and that sixteenth played three times more, got {faults:#?}");
}

#[test]
fn the_first_pass_of_a_roll_is_the_input_untouched_in_every_style() {
    for style in RepeatStyle::ALL.iter().copied() {
        let (input, out) = rolled(Repeat { style, ..Repeat::DEFAULT });
        let fault = untouched(&out, &input, None, 3.0 + SIXTEENTH);
        assert!(fault.is_none(), "wanted {style:?} to leave the song and the roll's live first sixteenth exactly as they came in, got {fault:?}");
        assert!(out[at(3.5)..at(4.0)] != input[at(3.5)..at(4.0)], "wanted {style:?} to replace the dry once the first pass is over");
    }
}

#[test]
fn the_dry_returns_untouched_once_the_crossfade_after_a_roll_is_over() {
    let (input, out) = rolled(Repeat::DEFAULT);
    let fault = untouched(&out, &input, Some(4.0), 7.0 + SIXTEENTH);
    assert!(fault.is_none(), "wanted the bar after a roll back to the input sample for sample, got {fault:?}");
    assert!(out[at(4.0) + 1..at(4.0) + SETTLED] != input[at(4.0) + 1..at(4.0) + SETTLED], "wanted the roll's last repeat crossfaded into the downbeat, not cut on it");
}

#[test]
fn a_length_longer_than_every_is_held_to_it_and_the_roll_fills_each_period() {
    let (_, held) = rolled(Repeat { every: Division::Quarter, length: Division::Bar, ..Repeat::DEFAULT });
    let (_, exact) = rolled(Repeat { every: Division::Quarter, length: Division::Quarter, ..Repeat::DEFAULT });
    assert!(held == exact, "wanted LENGTH 1/1 under EVERY 1/4 to play as LENGTH 1/4 does");
    let faults: Vec<String> = (0..8).flat_map(|beat| (1..4).map(move |pass| (f64::from(beat), f64::from(pass)))).filter_map(|(beat, pass)| replays(&held, (beat + SIXTEENTH * pass, beat + SIXTEENTH * (pass + 1.0)), beat)).collect();
    assert!(faults.is_empty(), "wanted every beat to roll its own first sixteenth to its end, got {faults:#?}");
}

#[test]
fn a_rate_longer_than_half_the_roll_is_held_to_half() {
    let (input, held) = rolled(Repeat { rate: Division::Bar, ..Repeat::DEFAULT });
    let (_, exact) = rolled(Repeat { rate: Division::Eighth, ..Repeat::DEFAULT });
    assert!(held == exact, "wanted RATE 1/1 in a quarter-note roll to play as RATE 1/8 does");
    let faults: Vec<String> = [untouched(&held, &input, None, 3.5), replays(&held, (3.5, 4.0), 3.0)].into_iter().flatten().collect();
    assert!(faults.is_empty(), "wanted the roll's first half live and its second half that half again, got {faults:#?}");
}

#[test]
fn a_build_holds_its_rate_to_a_quarter_of_the_roll() {
    let build = |rate| rolled(Repeat { style: RepeatStyle::Build, rate, ..Repeat::DEFAULT }).1;
    assert!(build(Division::Bar) == build(Division::Sixteenth), "wanted a Build at RATE 1/1 in a quarter-note roll to play as RATE 1/16 does");
    assert!(build(Division::Eighth) == build(Division::Sixteenth), "wanted a Build at RATE 1/8, half the roll, still held to a quarter of it");
    assert!(build(Division::ThirtySecond) != build(Division::Sixteenth), "wanted a RATE under the hold left as it is set");
}

#[test]
fn a_rate_under_half_the_roll_plays_as_it_is_set() {
    let (input, out) = rolled(Repeat { rate: Division::ThirtySecond, ..Repeat::DEFAULT });
    let step = SIXTEENTH / 2.0;
    let mut faults: Vec<String> = untouched(&out, &input, None, 3.0 + step).into_iter().collect();
    faults.extend((1..8).filter_map(|pass| replays(&out, (3.0 + step * f64::from(pass), 3.0 + step * f64::from(pass + 1)), 3.0)));
    assert!(faults.is_empty(), "wanted RATE 1/32 to play the roll's first thirty-second eight times over, got {faults:#?}");
}

#[test]
fn a_triplet_rate_cuts_the_roll_in_thirds() {
    let (input, out) = rolled(Repeat { rate: Division::Twelfth, ..Repeat::DEFAULT });
    let mut faults: Vec<String> = untouched(&out, &input, None, 3.0 + THIRD).into_iter().collect();
    faults.extend([1.0, 2.0].into_iter().filter_map(|pass| replays(&out, (3.0 + THIRD * pass, 3.0 + THIRD * (pass + 1.0)), 3.0)));
    assert!(faults.is_empty(), "wanted RATE 1/12 to play the beat's first triplet eighth three times, got {faults:#?}");
}

#[test]
fn a_dotted_length_rolls_for_a_beat_and_a_half() {
    let (input, out) = rolled(Repeat { length: Division::QuarterDotted, ..Repeat::DEFAULT });
    let mut faults: Vec<String> = untouched(&out, &input, None, 2.5 + SIXTEENTH).into_iter().collect();
    faults.extend((1..6).filter_map(|pass| replays(&out, (2.5 + SIXTEENTH * f64::from(pass), 2.5 + SIXTEENTH * f64::from(pass + 1)), 2.5)));
    faults.extend(untouched(&out, &input, Some(4.0), 6.5 + SIXTEENTH));
    assert!(faults.is_empty(), "wanted LENGTH 1/4. to roll from beat 2.5 to the bar's end and leave the next bar dry until its own roll, got {faults:#?}");
}

#[test]
fn every_and_length_take_dotted_and_triplet_values() {
    let (input, out) = rolled(Repeat { every: Division::HalfDotted, length: Division::Sixth, ..Repeat::DEFAULT });
    let mut faults = Vec::new();
    for end in [3.0, 6.0] {
        let start = end - 2.0 * THIRD;
        faults.extend(untouched(&out, &input, (end > 3.0).then_some(end - 3.0), start + SIXTEENTH));
        faults.extend(replays(&out, (start + SIXTEENTH, start + 2.0 * SIXTEENTH), start));
        faults.extend(replays(&out, (start + 2.0 * SIXTEENTH, end), start));
    }
    assert!(faults.is_empty(), "wanted EVERY 1/2. and LENGTH 1/6 to roll the last triplet quarter of every three beats, got {faults:#?}");
}

#[test]
fn the_last_pass_is_cut_where_the_roll_ends() {
    let (input, out) = rolled(Repeat { rate: Division::SixteenthDotted, ..Repeat::DEFAULT });
    let faults: Vec<String> = [untouched(&out, &input, None, 3.375), replays(&out, (3.375, 3.75), 3.0), replays(&out, (3.75, 4.0), 3.0), untouched(&out, &input, Some(4.0), 7.375)].into_iter().flatten().collect();
    assert!(faults.is_empty(), "wanted RATE 1/16. to play the slice once whole and once cut short at the bar line, then the dry, got {faults:#?}");
}

#[test]
fn each_side_rolls_its_own_slice() {
    let left = ramp(BEATS);
    let right: Vec<f32> = left.iter().rev().copied().collect();
    let (out_l, out_r) = Deck::new(Repeat::DEFAULT).play_both(&left, &right);
    let total = left.len() as f64;
    let faults: Vec<String> = (1..4)
        .flat_map(|pass| {
            let (from, until) = (at(3.0 + SIXTEENTH * f64::from(pass)), at(3.0 + SIXTEENTH * f64::from(pass + 1)));
            [pass_off(&out_l, from, until, at(3.0) as f64, 1.0), pass_off(&out_r, from, until, total - 1.0 - at(3.0) as f64, -1.0)]
        })
        .flatten()
        .collect();
    assert!(faults.is_empty(), "wanted the left to repeat the left's sixteenth and the right the right's, got {faults:#?}");
}

#[test]
fn the_wet_knob_blends_the_roll_with_the_dry() {
    let input = ramp(BEATS);
    let played = |wet: f64| {
        let mut deck = Deck::new(Repeat::DEFAULT);
        deck.slot.wet = wet;
        deck.play(&input)
    };
    let (dry, half, wet) = (played(0.0), played(0.5), played(1.0));
    assert!(dry == input, "wanted a wet of zero to pass the input untouched through every roll");
    let worst = half.iter().zip(input.iter().zip(&wet)).map(|(half, (dry, wet))| (half - (dry + wet) / 2.0).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-6, "wanted a wet of a half to sit halfway between the dry and the roll at every sample, got one {worst:e} off");
}
