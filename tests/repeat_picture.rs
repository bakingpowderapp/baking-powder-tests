use bp::division::Division;
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{Face, PITCH, READOUT_ROWS, READOUT_SCALE};
use bp::fx::params::{Repeat, RepeatStyle};
use bp::fx::{Kind, Params, Picture, Readings, Slot};
use bp::spectrum::CURVE;
use std::collections::HashSet;
use support::repeat::{Deck, at, ramp};

const STOPPED: f32 = f32::NEG_INFINITY;
const NO_ROLL: f32 = -1.0;
const MUTED_H: i32 = 3;
const PLAYHEAD_W: i32 = 2;
const STAIRS: usize = 4;
const A_PIXEL: i32 = 1;
const ROLL_START: f64 = 3.0;

struct Lane {
    x: i32,
    w: i32,
    floor: i32,
    blocks: Vec<Fill>,
}

impl Lane {
    fn across(&self, share: f64) -> i32 {
        self.x + (share * f64::from(self.w)).round() as i32
    }

    fn lefts(&self) -> Vec<i32> {
        self.blocks.iter().map(|block| block.rect.x).collect()
    }

    fn tall(&self) -> i32 {
        self.blocks.iter().map(|block| block.rect.h).max().unwrap_or(0)
    }

    fn shapes(&self) -> Vec<(Tone, i32)> {
        self.blocks.iter().map(|block| (block.tone, block.rect.h)).collect()
    }

    fn drawn(&self) -> Vec<(Rect, Tone)> {
        self.blocks.iter().map(|block| (block.rect, block.tone)).collect()
    }
}

fn drawn(repeat: Repeat, signal: f32, gauge: f32) -> Vec<Fill> {
    let slot = Slot { params: Params::Repeat(repeat), ..Slot::new(Kind::Repeat) };
    let (face, picture) = (Face::new(), Picture::new());
    let mut list = DrawList::new();
    slot.draw(&face, &mut list, &picture, Readings { gauge, deepest: 0.0, signal, strips: Default::default(), spectrum: None, cuts: [0.0; CURVE] });
    list.fills().to_vec()
}

fn floor_of(fills: &[Fill]) -> Rect {
    fills.iter().filter(|fill| fill.tone == Tone::Ink50 && fill.rect.h == 1 && fill.rect.y < READOUT_ROWS * PITCH).map(|fill| fill.rect).max_by_key(|rect| rect.w).expect("wanted the lane's floor line on the TV")
}

fn lane_in(fills: &[Fill]) -> Lane {
    let floor = floor_of(fills);
    let mut blocks: Vec<Fill> = fills.iter().filter(|fill| fill.tone != Tone::Ground && fill.rect.y + fill.rect.h == floor.y && fill.rect.x >= floor.x && fill.rect.x + fill.rect.w <= floor.x + floor.w).cloned().collect();
    blocks.sort_by_key(|block| block.rect.x);
    Lane { x: floor.x, w: floor.w, floor: floor.y, blocks }
}

fn lane(repeat: Repeat) -> Lane {
    lane_in(&drawn(repeat, STOPPED, NO_ROLL))
}

fn styled(style: RepeatStyle) -> Repeat {
    Repeat { style, ..Repeat::DEFAULT }
}

fn written(fills: &[Fill], text: &str) -> bool {
    let mut list = DrawList::new();
    list.text(0, 0, text, Tone::Ink100, READOUT_SCALE);
    let runs: Vec<Rect> = list.fills().iter().map(|fill| fill.rect).collect();
    let Some(&anchor) = runs.first() else {
        return false;
    };
    let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == Tone::Ink100).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
    inked.iter().filter(|&&(_, _, w, h)| (w, h) == (anchor.w, anchor.h)).any(|&(x, y, _, _)| runs.iter().all(|run| inked.contains(&(run.x + x - anchor.x, run.y + y - anchor.y, run.w, run.h))))
}

fn playheads(fills: &[Fill]) -> Vec<Rect> {
    let floor = floor_of(fills);
    fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == PLAYHEAD_W && fill.rect.y + fill.rect.h == floor.y + 1 && fill.rect.h > MUTED_H && fill.rect.x >= floor.x && fill.rect.x < floor.x + floor.w).map(|fill| fill.rect).collect()
}

fn left_of_lane(fills: &[Fill]) -> Vec<(Rect, Tone)> {
    let floor = floor_of(fills);
    fills.iter().filter(|fill| fill.rect.y < READOUT_ROWS * PITCH && fill.rect.x + fill.rect.w <= floor.x && fill.rect.y + fill.rect.h <= floor.y + 1).map(|fill| (fill.rect, fill.tone)).collect()
}

fn seams_heard(repeat: Repeat) -> Vec<f64> {
    let input = ramp(4.0);
    let out = Deck::new(repeat).play(&input);
    let (start, end) = (at(ROLL_START), at(4.0));
    (start + 1..end - 1).filter(|&frame| out[frame + 1] < out[frame] && out[frame] >= out[frame - 1]).map(|frame| (frame - start) as f64 / (end - start) as f64).collect()
}

#[test]
fn the_lane_draws_the_live_pass_and_each_repeat_as_its_own_block() {
    let lane = lane(Repeat::DEFAULT);
    let tall = lane.tall();
    assert_eq!(lane.shapes(), [(Tone::Ink50, tall), (Tone::Ink100, tall), (Tone::Ink100, tall), (Tone::Ink100, tall)], "wanted the live sixteenth in mid ink and its three repeats in full ink, all at full height");
    assert_eq!(lane.lefts(), [lane.across(0.0), lane.across(0.25), lane.across(0.5), lane.across(0.75)], "wanted the four passes a quarter of the lane each");
    assert!(lane.blocks.windows(2).all(|pair| pair[0].rect.x + pair[0].rect.w < pair[1].rect.x), "wanted a gap between one pass and the next");
    assert!(tall > 3 * MUTED_H && lane.floor > tall, "wanted the lane tall enough to tell a muted pass from a sounding one");
}

#[test]
fn the_lanes_blocks_start_where_the_sounds_repeats_start() {
    let shaped = [
        Repeat::DEFAULT,
        Repeat { rate: Division::ThirtySecond, ..Repeat::DEFAULT },
        Repeat { rate: Division::Twelfth, ..Repeat::DEFAULT },
        Repeat { rate: Division::SixteenthDotted, ..Repeat::DEFAULT },
        styled(RepeatStyle::Build),
        Repeat { rate: Division::ThirtySecond, ..styled(RepeatStyle::Build) },
        Repeat { rate: Division::Bar, ..Repeat::DEFAULT },
        Repeat { rate: Division::Bar, ..styled(RepeatStyle::Build) },
    ];
    for repeat in shaped {
        let (lane, seams) = (lane(repeat), seams_heard(repeat));
        let heard: Vec<i32> = std::iter::once(0.0).chain(seams.iter().copied()).map(|share| lane.across(share)).collect();
        let lefts = lane.lefts();
        assert_eq!(lefts.len(), heard.len(), "wanted one block for the live pass and one for each of the {} repeats heard with {repeat:?}, got {} blocks", seams.len(), lefts.len());
        assert!(lefts.iter().zip(&heard).all(|(left, heard)| (left - heard).abs() <= A_PIXEL), "wanted every block to start where its pass is heard to start with {repeat:?}, got blocks at {lefts:?} against seams at {heard:?}");
    }
}

#[test]
fn a_build_draws_its_passes_halving_each_quarter() {
    let lane = lane(styled(RepeatStyle::Build));
    let shares: Vec<f64> = [(0.0, 1), (0.25, 2), (0.5, 4), (0.75, 8)].into_iter().flat_map(|(from, passes)| (0..passes).map(move |pass| from + 0.25 * f64::from(pass) / f64::from(passes))).collect();
    let wanted: Vec<i32> = shares.iter().map(|share| lane.across(*share)).collect();
    assert_eq!(lane.lefts(), wanted, "wanted fifteen blocks, one, two, four and eight to the quarter");
    let widths: Vec<i32> = lane.blocks.iter().map(|block| block.rect.w).collect();
    assert!(widths[1] < widths[0] && widths[3] < widths[1] && widths[7] < widths[3], "wanted the blocks narrower each quarter, got widths {widths:?}");
}

#[test]
fn a_drop_draws_its_repeats_wider_as_they_slow() {
    let lane = lane(Repeat { length: Division::Half, rate: Division::Eighth, ..styled(RepeatStyle::Drop) });
    let mut shares = vec![0.0, 0.25];
    while let Some(from) = shares.last().copied().filter(|from| from + 0.25 / (1.0 - 0.65 * from) < 1.0) {
        shares.push(from + 0.25 / (1.0 - 0.65 * from));
    }
    let wanted: Vec<i32> = shares.iter().map(|share| lane.across(*share)).collect();
    assert_eq!(lane.lefts(), wanted, "wanted the live eighth and three repeats, each starting where the slower one before it ends");
    let widths: Vec<i32> = lane.blocks.iter().map(|block| block.rect.w).collect();
    assert!(widths[2] > widths[1] && widths[1] > widths[0], "wanted each whole repeat wider than the pass before it, got widths {widths:?}");
}

#[test]
fn a_chop_draws_its_muted_repeats_low() {
    let lane = lane(styled(RepeatStyle::Chop));
    let tall = lane.tall();
    assert_eq!(lane.shapes(), [(Tone::Ink50, tall), (Tone::Ink50, MUTED_H), (Tone::Ink100, tall), (Tone::Ink50, MUTED_H)], "wanted the first and third repeats drawn as low mid-ink stubs and the second at full height");
}

#[test]
fn a_fade_draws_each_repeat_lower_than_the_last() {
    let lane = lane(styled(RepeatStyle::Fade));
    let shapes = lane.shapes();
    assert_eq!(shapes.iter().map(|(tone, _)| *tone).collect::<Vec<Tone>>(), [Tone::Ink50, Tone::Ink100, Tone::Ink100, Tone::Ink100], "wanted the live pass and three repeats");
    assert!(shapes.windows(2).all(|pair| pair[1].1 < pair[0].1) && shapes[3].1 > MUTED_H, "wanted each repeat drawn lower than the pass before it and none as low as a muted one, got {shapes:?}");
}

#[test]
fn a_reverse_draws_each_repeat_as_rising_stairs() {
    let lane = lane(styled(RepeatStyle::Reverse));
    assert_eq!(lane.blocks.len(), 1 + 3 * STAIRS, "wanted the live pass and four stairs for each of three repeats");
    for repeat in lane.blocks[1..].chunks(STAIRS) {
        let heights: Vec<i32> = repeat.iter().map(|stair| stair.rect.h).collect();
        assert!(heights.windows(2).all(|pair| pair[1] > pair[0]) && heights[STAIRS - 1] == lane.tall(), "wanted the stairs of a repeat climbing to full height, got {heights:?}");
        assert!(repeat.iter().all(|stair| stair.tone == Tone::Ink100) && repeat.windows(2).all(|pair| pair[0].rect.x + pair[0].rect.w == pair[1].rect.x), "wanted a repeat's stairs in full ink side by side");
    }
}

#[test]
fn the_lane_draws_the_rate_and_length_the_unit_holds_them_to() {
    let held = [
        (Repeat { rate: Division::Bar, ..Repeat::DEFAULT }, Repeat { rate: Division::Eighth, ..Repeat::DEFAULT }, "RATE 1/1 as 1/8, half a quarter-note roll"),
        (Repeat { rate: Division::Bar, ..styled(RepeatStyle::Build) }, styled(RepeatStyle::Build), "a Build's RATE 1/1 as 1/16, a quarter of the roll"),
        (Repeat { every: Division::Quarter, length: Division::Bar, ..Repeat::DEFAULT }, Repeat { every: Division::Quarter, length: Division::Quarter, ..Repeat::DEFAULT }, "LENGTH 1/1 under EVERY 1/4 as 1/4"),
    ];
    for (set, plays, what) in held {
        assert_eq!(lane(set).drawn(), lane(plays).drawn(), "wanted the lane to draw {what}");
    }
}

#[test]
fn the_lane_is_the_roll_alone_wherever_it_sits() {
    let last = lane(Repeat::DEFAULT).drawn();
    for position in 1..=3 {
        assert_eq!(lane(Repeat { position, ..Repeat::DEFAULT }).drawn(), last, "wanted the lane to zoom on the roll the same in slot {position} as in the last");
    }
    assert!(left_of_lane(&drawn(Repeat { position: 1, ..Repeat::DEFAULT }, STOPPED, NO_ROLL)) != left_of_lane(&drawn(Repeat::DEFAULT, STOPPED, NO_ROLL)), "wanted the dial to move its wedge with the slot");
}

#[test]
fn the_caption_reads_the_slot_of_the_slots_there_are() {
    let caption = |repeat: Repeat, text: &str| written(&drawn(repeat, STOPPED, NO_ROLL), text);
    assert!(caption(Repeat::DEFAULT, "4 OF 4"), "wanted the caption at rest to read 4 OF 4");
    assert!(caption(Repeat { position: 3, ..Repeat::DEFAULT }, "3 OF 4"), "wanted slot 3 of four captioned 3 OF 4");
    assert!(!caption(Repeat { position: 3, ..Repeat::DEFAULT }, "4 OF 4"), "wanted the caption to follow the slot");
    assert!(caption(Repeat { position: 6, ..Repeat::DEFAULT }, "4 OF 4"), "wanted a slot past the count captioned as the last");
    assert!(caption(Repeat { every: Division::Bars2, length: Division::Sixteenth, position: 20, ..Repeat::DEFAULT }, "20 OF 32"), "wanted slot 20 of thirty-two captioned 20 OF 32");
    assert!(caption(Repeat { every: Division::Quarter, length: Division::Bar, ..Repeat::DEFAULT }, "1 OF 1"), "wanted a roll that fills its period captioned 1 OF 1");
}

#[test]
fn the_lane_playhead_shows_how_far_through_the_roll_the_song_is() {
    let floor = floor_of(&drawn(Repeat::DEFAULT, STOPPED, NO_ROLL));
    for through in [0.0f32, 0.5, 1.0] {
        let heads = playheads(&drawn(Repeat::DEFAULT, 0.9, through));
        let wanted = floor.x + (f64::from(through) * f64::from(floor.w - PLAYHEAD_W)).round() as i32;
        assert_eq!(heads.iter().map(|head| head.x).collect::<Vec<i32>>(), [wanted], "wanted one playhead {through} of the way across the lane, got {heads:?}");
    }
    assert!(playheads(&drawn(Repeat::DEFAULT, 0.5, NO_ROLL)).is_empty(), "wanted no lane playhead while the song plays outside the roll");
    assert!(playheads(&drawn(Repeat::DEFAULT, STOPPED, 0.5)).is_empty(), "wanted no lane playhead while stopped");
}

#[test]
fn the_dial_hand_sweeps_with_the_period_and_goes_when_stopped() {
    let dial = |signal: f32| left_of_lane(&drawn(Repeat::DEFAULT, signal, NO_ROLL));
    let (stopped, quarter, half) = (dial(STOPPED), dial(0.25), dial(0.5));
    assert!(quarter != stopped && half != stopped, "wanted a hand on the dial while the song plays");
    assert!(quarter != half, "wanted the hand to move as the period goes by");
    assert_eq!(dial(STOPPED), stopped, "wanted the stopped dial drawn the same every time");
    let ink = |fills: &[(Rect, Tone)]| fills.iter().filter(|(_, tone)| *tone == Tone::Ink100).map(|(rect, _)| rect.w * rect.h).sum::<i32>();
    assert!(ink(&quarter) > ink(&stopped), "wanted the hand drawn in full ink over the dial");
}
