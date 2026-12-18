use bp::division::Division;
use bp::fx::params::Repeat;
use support::FRAMES_PER_BEAT;
use support::repeat::{A_FRAME, CROSSFADE, Deck, SETTLED, at, dry_off, heard, pass_off, ramp, steady};

const BEATS: f64 = 8.0;
const SIXTEENTH: f64 = 0.25;
const MID_ROLL: f64 = 3.6;
const LEVEL: f32 = 0.5;
const SLOW_BPM: f64 = 90.0;
const SLOW_BEAT: usize = 32_000;
const NEAR: f32 = 0.01;
const JUST_INSIDE: f64 = 100.0 / FRAMES_PER_BEAT;
const ON_THE_LINE: f32 = 1e-6;

#[test]
fn stopped_the_input_passes_untouched() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let out = deck.stopped(&input);
    assert!(out == input, "wanted no roll with the song stopped, the input out sample for sample");
    assert_eq!((deck.phase(), deck.through()), (f32::NEG_INFINITY, -1.0), "wanted no playhead on the dial or the lane while stopped");
}

#[test]
fn a_play_begun_inside_a_roll_stays_dry_until_the_next_roll_starts() {
    let input = ramp(4.0);
    let out = Deck::from(Repeat::DEFAULT, 3.5).play(&input);
    let fault = dry_off(&out, &input, 0, at(3.75) - 1);
    assert!(fault.is_none(), "wanted a play begun at beat 3.5, halfway through a roll, dry to the end of that roll and on through the next bar's live first pass, got {fault:?}");
    let fault = pass_off(&out, at(3.75), at(4.0), at(3.5) as f64, 1.0);
    assert!(fault.is_none(), "wanted the next bar's roll, begun as the song crossed beat 7, to repeat its own first sixteenth, got {fault:?}");
}

#[test]
fn a_play_begun_on_a_rolls_first_frame_rolls() {
    let input = ramp(2.0);
    let out = Deck::from(Repeat::DEFAULT, 3.0).play(&input);
    let mut faults: Vec<String> = dry_off(&out, &input, 0, at(SIXTEENTH) - 1).into_iter().collect();
    faults.extend((1..4).filter_map(|pass| pass_off(&out, at(SIXTEENTH * f64::from(pass)), at(SIXTEENTH * f64::from(pass + 1)), 0.0, 1.0)));
    assert!(faults.is_empty(), "wanted a play begun exactly on beat 3 to roll that beat as a play from the top does, got {faults:#?}");
}

#[test]
fn a_play_begun_just_inside_a_roll_does_not_roll() {
    let input = ramp(1.0);
    let out = Deck::from(Repeat::DEFAULT, 3.0 + JUST_INSIDE).play(&input);
    assert!(out == input, "wanted a play begun a hundred frames after a roll's start to leave that roll out, the song never having crossed its start");
}

#[test]
fn a_stop_inside_a_roll_fades_back_to_the_input_and_rolls_no_more() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(MID_ROLL);
    let rolled = deck.play(&input[..split]);
    assert!(rolled[at(3.5)..] != input[at(3.5)..split], "wanted the roll sounding before the stop");
    let out = deck.stopped(&input[split..]);
    assert!(out[..SETTLED] != input[split..split + SETTLED], "wanted the repeat faded out over the crossfade, not cut on the stop");
    assert!(out[SETTLED..] == input[split + SETTLED..], "wanted the input untouched once the crossfade after the stop is over, and no roll at beat 7 with the song stopped");
    assert_eq!((deck.phase(), deck.through()), (f32::NEG_INFINITY, -1.0), "wanted both playheads gone once stopped");
}

#[test]
fn a_jump_out_of_a_roll_lets_it_go() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(MID_ROLL);
    deck.play(&input[..split]);
    deck.seek(1.0);
    let rest = &input[split..split + at(1.5)];
    let out = deck.play(rest);
    assert!(out[..SETTLED] != rest[..SETTLED], "wanted the repeat faded out over the crossfade after the jump");
    assert!(out[SETTLED..] == rest[SETTLED..], "wanted the dry untouched from beat 1 once the crossfade is over, the roll at beat 3 left behind by the jump");
}

#[test]
fn a_jump_onto_a_rolls_start_begins_it() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(1.0);
    deck.play(&input[..split]);
    deck.seek(3.0);
    let rest = &input[split..split + at(1.0)];
    let out = deck.play(rest);
    let mut faults: Vec<String> = dry_off(&out, rest, 0, at(SIXTEENTH) - 1).into_iter().collect();
    faults.extend((1..4).filter_map(|pass| pass_off(&out, at(SIXTEENTH * f64::from(pass)), at(SIXTEENTH * f64::from(pass + 1)), split as f64, 1.0)));
    assert!(faults.is_empty(), "wanted a jump landing exactly on beat 3 to roll from there, the live first pass untouched and what it heard repeated, got {faults:#?}");
}

#[test]
fn a_jump_from_one_roll_onto_the_next_repeats_only_the_new_slice() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(MID_ROLL);
    deck.play(&input[..split]);
    deck.seek(7.0);
    let rest = &input[split..split + at(1.0)];
    let out = deck.play(rest);
    let mut faults: Vec<String> = dry_off(&out, rest, SETTLED, at(SIXTEENTH) - 1).into_iter().collect();
    faults.extend((1..4).filter_map(|pass| pass_off(&out, at(SIXTEENTH * f64::from(pass)), at(SIXTEENTH * f64::from(pass + 1)), split as f64, 1.0)));
    assert!(faults.is_empty(), "wanted the roll at beat 7 to repeat what it heard after the jump and nothing of the roll left behind, got {faults:#?}");
}

#[test]
fn a_loop_that_wraps_at_a_rolls_end_comes_back_dry() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(4.0);
    deck.play(&input[..split]);
    deck.seek(0.0);
    let rest = &input[split..split + at(3.0)];
    let out = deck.play(rest);
    assert!(out[SETTLED..] == rest[SETTLED..], "wanted the loop's first three beats dry once the roll's last repeat has crossfaded out");
}

#[test]
fn a_restart_while_playing_ramps_the_muted_dry_back_over_the_crossfade() {
    let mut deck = Deck::new(Repeat::DEFAULT);
    deck.play(&steady(MID_ROLL, 0.0));
    deck.restart();
    deck.seek(0.0);
    let input = steady(1.0, LEVEL);
    let out = deck.play(&input);
    let wrong = (0..CROSSFADE).find(|&frame| (out[frame] - LEVEL * frame as f32 / CROSSFADE as f32).abs() > ON_THE_LINE);
    assert!(wrong.is_none(), "wanted a play begun while a roll of silence was still in flight to lift the dry it muted from silence in a straight line over the {CROSSFADE}-frame crossfade, got {:e} on frame {wrong:?}", wrong.map_or(0.0, |frame| out[frame]));
    assert!(out[SETTLED..] == input[SETTLED..], "wanted the input at full level once the crossfade is over");
}

#[test]
fn a_restart_crossfades_the_repeat_out_into_the_new_play() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(MID_ROLL);
    deck.play(&input[..split]);
    deck.restart();
    deck.seek(0.0);
    let rest = &input[split..split + at(1.0)];
    let out = deck.play(rest);
    let repeat = |frame: usize| (split + frame - at(3.5) + at(3.0)) as f64;
    let wanted = |frame: usize| {
        let share = frame as f64 / CROSSFADE as f64;
        (split + frame) as f64 * share + repeat(frame) * (1.0 - share)
    };
    let wrong = (0..CROSSFADE).find(|&frame| (heard(out[frame]) - wanted(frame)).abs() > A_FRAME);
    assert!(wrong.is_none(), "wanted the old repeat, still playing its pass from frame {}, to fade out in a straight line over the {CROSSFADE}-frame crossfade as the dry it muted rises in its place, got frame {:.1} heard on frame {wrong:?} against {:.1}", repeat(0), wrong.map_or(0.0, |frame| heard(out[frame])), wrong.map_or(0.0, wanted));
    assert!(heard(out[1]) < heard(rest[1]) - at(0.25) as f64, "wanted the old repeat still the most of what sounds on the frame after a restart, fading rather than cut");
    assert!(out[SETTLED..] == rest[SETTLED..], "wanted only the dry once the old repeat has faded");
}

#[test]
fn a_second_play_rolls_as_the_first_did() {
    let input = ramp(BEATS);
    let first = Deck::new(Repeat::DEFAULT).play(&input);
    let mut deck = Deck::new(Repeat::DEFAULT);
    deck.play(&input[..at(MID_ROLL)]);
    deck.stopped(&steady(1.0, 0.0));
    deck.restart();
    deck.seek(0.0);
    let second = deck.play(&input);
    assert!(second == first, "wanted a play after a stop inside a roll to come out sample for sample as a first play does");
}

#[test]
fn the_dial_hand_follows_the_beat_through_the_period() {
    let mut deck = Deck::new(Repeat::DEFAULT);
    deck.play(&steady(1.0, LEVEL));
    assert!((deck.phase() - 0.25).abs() < NEAR, "wanted the hand a quarter round a bar-long period after one beat, got {}", deck.phase());
    deck.play(&steady(4.5, LEVEL));
    assert!((deck.phase() - 0.375).abs() < NEAR, "wanted the hand back round to three eighths at beat 5.5, got {}", deck.phase());
    let mut halves = Deck::new(Repeat { every: Division::Half, ..Repeat::DEFAULT });
    halves.play(&steady(2.5, LEVEL));
    assert!((halves.phase() - 0.25).abs() < NEAR, "wanted the hand a quarter round a half-note period at beat 2.5, got {}", halves.phase());
}

#[test]
fn the_lane_playhead_shows_only_while_a_roll_is_in_flight() {
    let mut deck = Deck::new(Repeat::DEFAULT);
    deck.play(&steady(2.0, LEVEL));
    assert_eq!(deck.through(), -1.0, "wanted no lane playhead at beat 2, outside the roll");
    deck.play(&steady(1.5, LEVEL));
    assert!((deck.through() - 0.5).abs() < NEAR, "wanted the lane playhead halfway at beat 3.5, got {}", deck.through());
    deck.play(&steady(0.25, LEVEL));
    assert!((deck.through() - 0.75).abs() < NEAR, "wanted the lane playhead three quarters through at beat 3.75, got {}", deck.through());
    deck.play(&steady(0.5, LEVEL));
    assert_eq!(deck.through(), -1.0, "wanted the lane playhead gone once the roll has ended");
}

#[test]
fn a_roll_lands_on_the_beat_at_another_tempo() {
    let frames = 8 * SLOW_BEAT;
    let input: Vec<f32> = ramp(BEATS * SLOW_BEAT as f64 / FRAMES_PER_BEAT);
    assert_eq!(input.len(), frames, "wanted eight beats of input at {SLOW_BPM} bpm");
    let out = Deck::new(Repeat::DEFAULT).at_tempo(SLOW_BPM).play(&input);
    let (start, pass) = (3 * SLOW_BEAT, SLOW_BEAT / 4);
    let mut faults: Vec<String> = dry_off(&out, &input, 0, start + pass - 1).into_iter().collect();
    faults.extend((1..4usize).filter_map(|turn| pass_off(&out, start + pass * turn, start + pass * (turn + 1), start as f64, 1.0)));
    faults.extend(dry_off(&out, &input, 4 * SLOW_BEAT + SETTLED, 7 * SLOW_BEAT + pass - 1));
    assert!(faults.is_empty(), "wanted the roll on the fourth beat at {SLOW_BPM} bpm, its sixteenths {pass} frames long, got {faults:#?}");
}

#[test]
fn a_setting_changed_between_rolls_shapes_the_next_one() {
    let input = ramp(BEATS);
    let mut deck = Deck::new(Repeat::DEFAULT);
    let split = at(5.0);
    let mut out = deck.play(&input[..split]);
    if let bp::fx::Params::Repeat(repeat) = &mut deck.slot.params {
        repeat.rate = Division::Eighth;
    }
    out.extend(deck.play(&input[split..]));
    let faults: Vec<String> = [pass_off(&out, at(3.25), at(3.5), at(3.0) as f64, 1.0), dry_off(&out, &input, at(4.0) + SETTLED, at(7.5) - 1), pass_off(&out, at(7.5), at(8.0), at(7.0) as f64, 1.0)].into_iter().flatten().collect();
    assert!(faults.is_empty(), "wanted the first bar rolled in sixteenths and, RATE turned to 1/8 at beat 5, the second in eighths, got {faults:#?}");
}
