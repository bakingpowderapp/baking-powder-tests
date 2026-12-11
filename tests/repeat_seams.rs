use bp::division::Division;
use bp::fx::params::{Repeat, RepeatStyle};
use support::repeat::{CROSSFADE, Deck, at, steady};

const BEATS: f64 = 8.0;
const LEVEL: f32 = 0.5;
const HELD: f32 = 1e-4;
const SLOPE_ROOM: f32 = 1.3;
const RATES: [Division; 6] = [Division::Eighth, Division::Sixteenth, Division::Twelfth, Division::ThirtySecond, Division::SixteenthDotted, Division::SixtyFourth];
const UNBROKEN: [RepeatStyle; 4] = [RepeatStyle::Stutter, RepeatStyle::Reverse, RepeatStyle::Build, RepeatStyle::Drop];
const FASTEST_BPM: f64 = 300.0;
const FASTEST_CROSSFADE: usize = 75;
const A_SECOND: usize = 48_000;
const LENGTHS: [Division; 6] = [Division::Half, Division::QuarterDotted, Division::Quarter, Division::Sixth, Division::Eighth, Division::Sixteenth];
const FLOOR: f32 = 0.49;
const FASTEST_ROLL: usize = 600;
const FASTEST_PASS: usize = 150;

fn steepest(out: &[f32]) -> f32 {
    out.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0f32, f32::max)
}

fn furthest(out: &[f32]) -> f32 {
    out.iter().map(|sample| (sample - LEVEL).abs()).fold(0.0f32, f32::max)
}

#[test]
fn no_seam_dips_under_a_steady_input_at_any_rate() {
    let mut dips = Vec::new();
    for style in UNBROKEN {
        for rate in RATES {
            let out = Deck::new(Repeat { style, rate, ..Repeat::DEFAULT }).play(&steady(BEATS, LEVEL));
            let off = furthest(&out);
            if off > HELD {
                dips.push(format!("{style:?} at RATE {}: a sample {off:e} from the input's level", rate.name()));
            }
        }
    }
    assert!(dips.is_empty(), "wanted a steady input held at its level through the roll's start, every seam and its end, got {dips:#?}");
}

#[test]
fn no_setting_dips_a_steady_input_towards_silence() {
    let mut dips = Vec::new();
    for style in UNBROKEN {
        for length in LENGTHS {
            for rate in bp::fx::params::repeat::RATES.iter().copied() {
                let out = Deck::new(Repeat { style, length, rate, ..Repeat::DEFAULT }).play(&steady(BEATS, LEVEL));
                let (lowest, highest) = out.iter().fold((f32::MAX, f32::MIN), |(low, high), sample| (low.min(*sample), high.max(*sample)));
                if lowest < FLOOR * LEVEL || highest > LEVEL + HELD {
                    dips.push(format!("{style:?} at LENGTH {} and RATE {}: between {lowest} and {highest}", length.name(), rate.name()));
                }
            }
        }
    }
    assert!(dips.is_empty(), "wanted a steady input never under half its level nor over it at any LENGTH and RATE, however short the last pass is cut, got {dips:#?}");
}

#[test]
fn no_seam_steps_faster_than_the_crossfade_in_any_style() {
    let limit = SLOPE_ROOM * LEVEL / CROSSFADE as f32;
    let mut clicks = Vec::new();
    for style in RepeatStyle::ALL.iter().copied() {
        for rate in RATES {
            let out = Deck::new(Repeat { style, rate, ..Repeat::DEFAULT }).play(&steady(BEATS, LEVEL));
            let step = steepest(&out);
            if step > limit {
                clicks.push(format!("{style:?} at RATE {}: a step of {step:e} between two samples", rate.name()));
            }
        }
    }
    assert!(clicks.is_empty(), "wanted no step between samples steeper than a 3 ms fade of the input's level, {limit:e}, got {clicks:#?}");
}

#[test]
fn a_seam_is_a_three_millisecond_fade() {
    let out = Deck::new(Repeat { style: RepeatStyle::Chop, ..Repeat::DEFAULT }).play(&steady(BEATS, LEVEL));
    let seam = at(3.25);
    assert_eq!(out[seam], LEVEL, "wanted the dry whole on the frame the first repeat starts");
    for (frames, share) in [(CROSSFADE / 4, 0.75), (CROSSFADE / 2, 0.5), (3 * CROSSFADE / 4, 0.25)] {
        let (got, wanted) = (out[seam + frames], LEVEL * share);
        assert!((got - wanted).abs() < 0.01 * LEVEL, "wanted the dry {share} of its level {frames} frames into a muted repeat, a straight 3 ms fade, got {got}");
    }
    assert_eq!(out[seam + CROSSFADE + 2], 0.0, "wanted the dry gone once 3 ms have passed");
    let back = at(4.0);
    assert_eq!(out[back - 1], 0.0, "wanted the muted last repeat silent to the roll's end");
    assert!((out[back + CROSSFADE / 2] - LEVEL / 2.0).abs() < 0.01 * LEVEL, "wanted the dry halfway back 1.5 ms after the roll ends, got {}", out[back + CROSSFADE / 2]);
    assert_eq!(out[back + CROSSFADE + 2], LEVEL, "wanted the dry whole again 3 ms after the roll ends");
}

#[test]
fn the_shortest_build_at_the_fastest_tempo_crossfades_in_half_a_pass() {
    let repeat = Repeat { every: Division::ThirtySecond, length: Division::SixtyFourth, style: RepeatStyle::Build, ..Repeat::DEFAULT };
    let out = Deck::new(repeat).at_tempo(FASTEST_BPM).play(&vec![LEVEL; A_SECOND]);
    let off = furthest(&out);
    assert!(off < HELD, "wanted a steady input held at its level through passes of {FASTEST_PASS} frames, got a sample {off:e} away");
    let input: Vec<f32> = (0..A_SECOND).map(|frame| frame as f32 / A_SECOND as f32).collect();
    let ramped = Deck::new(repeat).at_tempo(FASTEST_BPM).play(&input);
    let (start, seam) = (FASTEST_ROLL, FASTEST_ROLL + FASTEST_PASS);
    let over = FASTEST_CROSSFADE + 2;
    assert!((ramped[seam + over] - input[start + over]).abs() < 1e-6, "wanted the first repeat alone {over} frames after it starts, the crossfade held to half the {FASTEST_PASS}-frame pass, got {:e} against the slice's {:e}", ramped[seam + over], input[start + over]);
    let halfway = FASTEST_CROSSFADE / 2;
    let left = (1.0 - halfway as f32 / FASTEST_CROSSFADE as f32) * FASTEST_PASS as f32 / A_SECOND as f32;
    let got = ramped[seam + halfway] - input[start + halfway];
    assert!((got - left).abs() < 1e-4, "wanted the dry about half faded {halfway} frames into the first repeat, {left:e} above the slice, got {got:e}");
}
