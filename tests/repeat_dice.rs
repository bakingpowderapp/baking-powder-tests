use bp::division::Division;
use bp::fx::params::Repeat;
use support::repeat::{Deck, at, dry_off, pass_off, ramp, steady};

const BEATS: f64 = 64.0;
const ROLLS: usize = 64;
const ROLL: f64 = 0.5;
const SLICE: usize = 3_000;
const NEAR: usize = 3;
const RISING: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
const HALF_WAY: std::ops::RangeInclusive<usize> = 16..=48;
const LEVEL: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Roll {
    Plain,
    Skipped,
    Halved,
    Doubled,
}

fn diced(dice: f64) -> Repeat {
    Repeat { every: Division::Quarter, length: Division::Eighth, rate: Division::ThirtySecond, dice, ..Repeat::DEFAULT }
}

fn start_of(roll: usize) -> usize {
    at(roll as f64 + 1.0 - ROLL)
}

fn kind(out: &[f32], input: &[f32], roll: usize, slice: usize) -> Roll {
    let (start, end) = (start_of(roll), at(roll as f64 + 1.0));
    let Some(first) = (start..end).find(|frame| out[*frame] != input[*frame]) else {
        return Roll::Skipped;
    };
    let live = first - start;
    [(Roll::Halved, slice / 2), (Roll::Plain, slice), (Roll::Doubled, slice * 2)]
        .into_iter()
        .find(|(_, frames)| live.abs_diff(*frames) <= NEAR)
        .map(|(kind, _)| kind)
        .unwrap_or_else(|| panic!("wanted roll {roll} to leave its live pass at half, once or twice the {slice}-frame slice, got the first repeat {live} frames in"))
}

fn kinds_of(repeat: Repeat, slice: usize) -> (Vec<Roll>, Vec<f32>, Vec<f32>) {
    let input = ramp(BEATS);
    let out = Deck::new(repeat).play(&input);
    let kinds = (0..ROLLS).map(|roll| kind(&out, &input, roll, slice)).collect();
    (kinds, input, out)
}

fn kinds(dice: f64) -> Vec<Roll> {
    kinds_of(diced(dice), SLICE).0
}

fn count(kinds: &[Roll], wanted: Roll) -> usize {
    kinds.iter().filter(|kind| **kind == wanted).count()
}

#[test]
fn with_no_dice_every_roll_plays_as_set() {
    let kinds = kinds(0.0);
    assert_eq!(count(&kinds, Roll::Plain), ROLLS, "wanted all {ROLLS} rolls at the set RATE with DICE at zero, got {kinds:?}");
}

#[test]
fn full_dice_change_every_roll_three_ways() {
    let kinds = kinds(1.0);
    let (skipped, halved, doubled) = (count(&kinds, Roll::Skipped), count(&kinds, Roll::Halved), count(&kinds, Roll::Doubled));
    assert_eq!(count(&kinds, Roll::Plain), 0, "wanted no roll left as set with DICE at full, got {kinds:?}");
    assert!(skipped > 0 && halved > 0 && doubled > 0, "wanted some rolls skipped, some at half RATE and some at double, got {skipped} skipped, {halved} halved and {doubled} doubled");
    assert!(halved + doubled > skipped, "wanted a changed roll more often re-timed than skipped, got {skipped} skipped against {halved} halved and {doubled} doubled");
}

#[test]
fn rising_dice_only_add_changes() {
    let steps: Vec<Vec<Roll>> = RISING.iter().map(|dice| kinds(*dice)).collect();
    for (pair, dice) in steps.windows(2).zip(RISING.windows(2)) {
        for (roll, (lower, higher)) in pair[0].iter().zip(&pair[1]).enumerate() {
            assert!(*lower == Roll::Plain || lower == higher, "wanted roll {roll}, {lower:?} with DICE at {}, kept that way at {}, got {higher:?}", dice[0], dice[1]);
        }
        let (fewer, more) = (ROLLS - count(&pair[0], Roll::Plain), ROLLS - count(&pair[1], Roll::Plain));
        assert!(more > fewer, "wanted more rolls changed with DICE at {} than at {}, got {more} against {fewer}", dice[1], dice[0]);
    }
    let half = ROLLS - count(&steps[2], Roll::Plain);
    assert!(HALF_WAY.contains(&half), "wanted about half the rolls changed with DICE at a half, got {half} of {ROLLS}");
}

#[test]
fn the_dice_fall_the_same_on_every_playback() {
    let (_, input, first) = kinds_of(diced(0.5), SLICE);
    let again = Deck::new(diced(0.5)).play(&input);
    assert!(again == first, "wanted a second unit to dice every roll as the first did, sample for sample");
    let mut deck = Deck::new(diced(0.5));
    deck.play(&input[..at(10.3)]);
    deck.stopped(&steady(1.0, 0.0));
    deck.restart();
    deck.seek(0.0);
    assert!(deck.play(&input) == first, "wanted a second play on the same unit to dice every roll as its first play did");
}

#[test]
fn a_play_begun_mid_song_dices_each_roll_as_a_play_from_the_top_does() {
    let (whole, input, _) = kinds_of(diced(0.5), SLICE);
    let from = ROLLS / 2;
    let offset = at(from as f64);
    let mut out = input[..offset].to_vec();
    out.extend(Deck::from(diced(0.5), from as f64).play(&input[offset..]));
    let late: Vec<Roll> = (from..ROLLS).map(|roll| kind(&out, &input, roll, SLICE)).collect();
    assert_eq!(late, whole[from..], "wanted the rolls from beat {from} diced by where they sit in the song, not by how many have played");
}

#[test]
fn a_halved_roll_repeats_half_the_slice_and_a_doubled_one_twice_it() {
    let (kinds, input, out) = kinds_of(diced(1.0), SLICE);
    let halved = kinds.iter().position(|kind| *kind == Roll::Halved).expect("wanted a halved roll among the diced ones");
    let doubled = kinds.iter().position(|kind| *kind == Roll::Doubled).expect("wanted a doubled roll among the diced ones");
    let skipped = kinds.iter().position(|kind| *kind == Roll::Skipped).expect("wanted a skipped roll among the diced ones");
    let mut faults = Vec::new();
    let half = SLICE / 2;
    let start = start_of(halved);
    faults.extend((1..8usize).filter_map(|pass| pass_off(&out, start + half * pass, start + half * (pass + 1), start as f64, 1.0)));
    let start = start_of(doubled);
    faults.extend(dry_off(&out, &input, start, start + 2 * SLICE - 1));
    faults.extend(pass_off(&out, start + 2 * SLICE, start + 4 * SLICE, start as f64, 1.0));
    let start = start_of(skipped);
    faults.extend(dry_off(&out, &input, start, start + 4 * SLICE));
    assert!(faults.is_empty(), "wanted roll {halved} in eight passes of half the slice, roll {doubled} in two of twice it and roll {skipped} left dry, got {faults:#?}");
}

#[test]
fn a_roll_that_cannot_double_halves_instead() {
    let wide = Repeat { rate: Division::Sixteenth, ..diced(1.0) };
    let (held, _, _) = kinds_of(wide, 2 * SLICE);
    let free = kinds(1.0);
    for (roll, (held, free)) in held.iter().zip(&free).enumerate() {
        let wanted = if *free == Roll::Skipped { Roll::Skipped } else { Roll::Halved };
        assert_eq!(*held, wanted, "wanted roll {roll}, {free:?} where RATE has room both ways, {wanted:?} where RATE already fills half the roll");
    }
}

#[test]
fn a_roll_that_can_neither_halve_nor_double_is_skipped() {
    let tight = Repeat { every: Division::Sixteenth, length: Division::SixtyFourth, rate: Division::SixtyFourth, dice: 1.0, ..Repeat::DEFAULT };
    let input = ramp(8.0);
    let plain = Deck::new(Repeat { dice: 0.0, ..tight }).play(&input);
    assert!(plain != input, "wanted the roll heard with DICE at zero");
    let out = Deck::new(tight).play(&input);
    assert!(out == input, "wanted every diced roll skipped where the slice is already the shortest and half the roll, the input out untouched");
}

#[test]
fn the_dice_follow_the_period_not_the_slot() {
    let last = kinds(0.5);
    let input = ramp(BEATS);
    let out = Deck::new(Repeat { position: 1, ..diced(0.5) }).play(&input);
    let first: Vec<Roll> = (0..ROLLS)
        .map(|roll| {
            let (start, end) = (at(roll as f64), at(roll as f64 + ROLL));
            match (start..end).find(|frame| out[*frame] != input[*frame]).map(|frame| frame - start) {
                None => Roll::Skipped,
                Some(live) if live.abs_diff(SLICE / 2) <= NEAR => Roll::Halved,
                Some(live) if live.abs_diff(SLICE) <= NEAR => Roll::Plain,
                Some(_) => Roll::Doubled,
            }
        })
        .collect();
    assert_eq!(first, last, "wanted each period's roll diced the same way in its first slot as in its last");
}

#[test]
fn a_skipped_roll_shows_no_lane_playhead() {
    let kinds = kinds(1.0);
    let skipped = kinds.iter().position(|kind| *kind == Roll::Skipped).expect("wanted a skipped roll among the diced ones");
    let played = kinds.iter().position(|kind| *kind != Roll::Skipped).expect("wanted a roll that plays among the diced ones");
    let through = |roll: usize| {
        let mut deck = Deck::new(diced(1.0));
        deck.play(&steady(roll as f64 + 0.75, LEVEL));
        deck.through()
    };
    assert_eq!(through(skipped), -1.0, "wanted no lane playhead halfway through roll {skipped}, which the dice skip");
    assert!((through(played) - 0.5).abs() < 0.01, "wanted the lane playhead halfway through roll {played}, which plays, got {}", through(played));
}
