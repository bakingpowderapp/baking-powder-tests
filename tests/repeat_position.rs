use bp::division::Division;
use bp::face::{Face, Faced, View};
use bp::fx::params::Repeat;
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::DEFAULT_BPM;
use support::centre;
use support::repeat::{Deck, SETTLED, at, dry_off, pass_off, ramp};

const CELLS: usize = 64;
const SPAN: usize = 256;
const BAND: &str = "ROLL";
const POSITION: &str = "POSITION";
const LANE_TOP: f64 = 16.0;
const LANE_SLOTS: usize = 15;
const FAR: i32 = 4_000;
const WILD: f64 = 1e12;
const THIRD: f64 = 1.0 / 3.0;

fn row(repeat: Repeat) -> Slot {
    Slot { params: Params::Repeat(repeat), ..Slot::new(Kind::Repeat) }
}

fn repeat_of(slot: &Slot) -> Repeat {
    match slot.params {
        Params::Repeat(repeat) => repeat,
        other => panic!("wanted a Repeat row, got {other:?}"),
    }
}

fn set(every: Division, length: Division, position: usize) -> Repeat {
    Repeat { every, length, position, ..Repeat::DEFAULT }
}

fn cell(slot: &Slot) -> usize {
    (0..CELLS).find(|&cell| slot.setting_of(cell).is_some_and(|(band, name, _)| (band, name) == (BAND, POSITION))).expect("wanted a POSITION cell on Repeat's face")
}

fn shown(slot: &Slot) -> f64 {
    slot.setting_of(cell(slot)).map(|(_, _, value)| value).expect("wanted the POSITION cell's value")
}

fn stored(slot: &Slot) -> usize {
    repeat_of(slot).position
}

fn assigned(repeat: Repeat, value: f64) -> (usize, f64) {
    let mut slot = row(repeat);
    slot.assign(BAND, POSITION, value);
    (stored(&slot), shown(&slot))
}

fn typed(repeat: Repeat, text: &str) -> (usize, f64) {
    let mut slot = row(repeat);
    let mut face = Face::new().keyed();
    face.pick(cell(&slot));
    let mut letters = text.chars();
    assert!(slot.begin(&mut face, letters.next()), "wanted typing to open an entry on the POSITION cell");
    for letter in letters {
        slot.key(&mut face, Key::Char(letter), false, DEFAULT_BPM);
    }
    slot.key(&mut face, Key::Return, false, DEFAULT_BPM);
    (stored(&slot), shown(&slot))
}

fn lane_travel(slot: usize) -> f64 {
    (slot as f64 - 1.0) / (LANE_TOP - 1.0)
}

fn laned(repeat: Repeat, travel: f64) -> Repeat {
    let mut slot = row(repeat);
    assert!(slot.params.set_travel(BAND, POSITION, travel), "wanted POSITION to take a lane's travel");
    repeat_of(&slot)
}

fn sits(repeat: Repeat, start: f64, end: f64) -> Vec<String> {
    let period = repeat.every.beats();
    let slice = repeat.rate.beats().min((end - start) / 2.0);
    let input = ramp(period + start + slice);
    let out = Deck::new(repeat).play(&input);
    [dry_off(&out, &input, 0, at(start + slice) - 1), pass_off(&out, at(start + slice), at(start + 2.0 * slice), at(start) as f64, 1.0), dry_off(&out, &input, at(end) + SETTLED, at(period + start + slice) - 1)].into_iter().flatten().collect()
}

#[test]
fn a_period_holds_as_many_slots_as_whole_lengths_fit_in_it() {
    let counted = [
        (Division::Bar, Division::Quarter, 4),
        (Division::Bar, Division::Sixteenth, 16),
        (Division::Bars2, Division::Sixteenth, 32),
        (Division::Bar, Division::Third, 3),
        (Division::Bar, Division::QuarterDotted, 2),
        (Division::HalfDotted, Division::Sixth, 4),
        (Division::Quarter, Division::Quarter, 1),
        (Division::Quarter, Division::Bar, 1),
        (Division::Bars16, Division::SixtyFourth, 1024),
    ];
    for (every, length, slots) in counted {
        assert_eq!(set(every, length, 0).slots(), slots, "wanted {slots} slots with EVERY {} and LENGTH {}", every.name(), length.name());
    }
}

#[test]
fn at_rest_the_roll_takes_the_last_slot_and_ends_on_the_period() {
    assert_eq!((Repeat::DEFAULT.position, Repeat::DEFAULT.slot(), Repeat::DEFAULT.slots()), (0, 4, 4), "wanted Repeat at rest on the last of its four slots, stored as no slot at all");
    for (every, length, start, end) in [(Division::Bar, Division::Quarter, 3.0, 4.0), (Division::Bar, Division::Eighth, 3.5, 4.0), (Division::Half, Division::Quarter, 1.0, 2.0), (Division::Bars2, Division::Half, 6.0, 8.0)] {
        let faults = sits(set(every, length, 0), start, end);
        assert!(faults.is_empty(), "wanted the last slot of EVERY {} and LENGTH {} from beat {start} to {end}, leading into the next period, got {faults:#?}", every.name(), length.name());
    }
}

#[test]
fn each_slot_sits_one_length_after_the_one_before_counted_from_the_periods_start() {
    for slot in 1..=4 {
        let start = slot as f64 - 1.0;
        let faults = sits(set(Division::Bar, Division::Quarter, slot), start, start + 1.0);
        assert!(faults.is_empty(), "wanted slot {slot} of a bar in quarter notes from beat {start}, got {faults:#?}");
    }
    let faults = sits(set(Division::Bar, Division::Sixteenth, 7), 1.5, 1.75);
    assert!(faults.is_empty(), "wanted slot 7 of a bar in sixteenths from beat 1.5 to 1.75, got {faults:#?}");
    let faults = sits(set(Division::Bars2, Division::Sixteenth, 20), 4.75, 5.0);
    assert!(faults.is_empty(), "wanted slot 20 of two bars in sixteenths from beat 4.75 to 5, got {faults:#?}");
}

#[test]
fn slots_are_counted_back_from_the_periods_end_where_length_does_not_divide_it() {
    let faults = sits(set(Division::HalfDotted, Division::Sixth, 0), 3.0 - 2.0 * THIRD, 3.0);
    assert!(faults.is_empty(), "wanted the last slot of three beats in triplet quarters to end on the period, got {faults:#?}");
    let faults = sits(set(Division::HalfDotted, Division::Sixth, 1), THIRD, 1.0);
    assert!(faults.is_empty(), "wanted the first of its four slots one length on from a third of a beat, the part of the period no whole slot fills, got {faults:#?}");
}

#[test]
fn a_slot_past_the_count_plays_as_the_last_and_is_kept() {
    let past = set(Division::Bar, Division::Quarter, 6);
    assert_eq!((past.slot(), past.position), (4, 6), "wanted slot 6 of four read as the last and kept as 6");
    let input = ramp(8.0);
    assert!(Deck::new(past).play(&input) == Deck::new(set(Division::Bar, Division::Quarter, 0)).play(&input), "wanted slot 6 of four to play as the last slot does");
    let mut slot = row(past);
    assert_eq!((shown(&slot), stored(&slot)), (4.0, 6), "wanted the face to show the last slot and leave the stored one alone");
    slot.assign(BAND, "LENGTH", Division::Eighth.index() as f64);
    assert_eq!((shown(&slot), stored(&slot)), (6.0, 6), "wanted slot 6 back once LENGTH makes eight slots");
    let faults = sits(repeat_of(&slot), 2.5, 3.0);
    assert!(faults.is_empty(), "wanted the roll back on slot 6 of eight, beats 2.5 to 3, got {faults:#?}");
}

#[test]
fn the_last_slot_stays_last_whatever_every_and_length_become() {
    let mut slot = Slot::new(Kind::Repeat);
    for (every, length) in [(Division::Bars2, Division::Sixteenth), (Division::Half, Division::Eighth), (Division::Bars4, Division::Bar), (Division::Quarter, Division::SixtyFourth), (Division::Quarter, Division::Bar)] {
        slot.assign(BAND, "EVERY", every.index() as f64);
        slot.assign(BAND, "LENGTH", length.index() as f64);
        let repeat = repeat_of(&slot);
        assert_eq!((repeat.position, repeat.slot()), (0, repeat.slots()), "wanted a roll left on the last slot still there at EVERY {} and LENGTH {}", every.name(), length.name());
    }
}

#[test]
fn the_song_holds_the_slot_as_a_whole_number_and_leaves_the_last_out() {
    let saved = row(set(Division::Bar, Division::Quarter, 3)).to_json();
    assert_eq!(saved.get("position").and_then(Json::as_f64), Some(3.0), "wanted slot 3 saved as the number 3, got {}", saved.write());
    assert!(row(Repeat::DEFAULT).to_json().get("position").is_none(), "wanted the last slot left out of the song");
    let held = row(set(Division::Bar, Division::Quarter, 20)).to_json();
    assert_eq!(held.get("position").and_then(Json::as_f64), Some(20.0), "wanted a slot past the count saved as it is stored, got {}", held.write());
}

#[test]
fn a_position_read_from_a_song_is_rounded_and_a_negative_one_is_the_last_slot() {
    let read = |value: &str| {
        let json = json::parse(&format!(r#"{{"kind":"repeat","position":{value}}}"#)).expect("wanted the row to parse");
        repeat_of(&Slot::from_json(&json).expect("wanted the row to open")).position
    };
    assert_eq!((read("3"), read("2.7"), read("2.2"), read("0.4")), (3, 3, 2, 0), "wanted a fraction rounded to the nearest slot");
    assert_eq!((read("-2"), read("0")), (0, 0), "wanted a negative position and zero read as the last slot");
    assert_eq!(read("20"), 20, "wanted a slot past the count kept as written, to return when the slots do");
    let json = json::parse(r#"{"kind":"repeat"}"#).expect("wanted the row to parse");
    assert_eq!(repeat_of(&Slot::from_json(&json).expect("wanted the row to open")).position, 0, "wanted a row with no position on the last slot");
}

#[test]
fn the_cell_shows_the_slot_and_a_number_set_on_it_lands_among_the_slots() {
    let four = set(Division::Bar, Division::Quarter, 0);
    assert_eq!(shown(&row(four)), 4.0, "wanted the cell at rest to show slot 4 of four");
    assert_eq!(assigned(four, 2.0), (2, 2.0), "wanted slot 2 stored and shown");
    assert_eq!(assigned(four, 2.4), (2, 2.0), "wanted a fraction rounded to its slot");
    assert_eq!(assigned(four, 4.0), (0, 4.0), "wanted the last slot stored as the last, not as slot 4");
    assert_eq!(assigned(four, 9.0), (0, 4.0), "wanted a number past the last slot to give the last slot");
    assert_eq!((assigned(four, 0.0), assigned(four, -3.0)), ((1, 1.0), (1, 1.0)), "wanted a number under 1 to give slot 1");
    assert_eq!(assigned(set(Division::Bars2, Division::Sixteenth, 0), 20.0), (20, 20.0), "wanted slot 20 of thirty-two reached from the cell");
}

#[test]
fn a_period_of_one_slot_keeps_the_cell_on_it() {
    let one = set(Division::Quarter, Division::Quarter, 0);
    for value in [0.0, 1.0, 2.0, 16.0] {
        assert_eq!(assigned(one, value), (0, 1.0), "wanted the only slot kept, stored as the last, with {value} set on the cell");
    }
}

#[test]
fn a_typed_number_lands_on_its_slot_and_one_past_the_last_gives_the_last() {
    let four = set(Division::Bar, Division::Quarter, 0);
    assert_eq!(typed(four, "2"), (2, 2.0), "wanted a typed 2 on slot 2");
    assert_eq!(typed(four, "9"), (0, 4.0), "wanted a typed 9 of four on the last slot");
    assert_eq!(typed(four, "0"), (1, 1.0), "wanted a typed 0 on slot 1");
    assert_eq!(typed(set(Division::Bars2, Division::Sixteenth, 0), "20"), (20, 20.0), "wanted a typed 20 of thirty-two on slot 20");
    assert_eq!(typed(set(Division::Bars2, Division::Sixteenth, 0), "99"), (0, 32.0), "wanted a typed 99 of thirty-two on the last slot");
}

#[test]
fn a_nudge_steps_one_slot_and_stops_at_either_end() {
    let mut slot = row(set(Division::Bar, Division::Quarter, 2));
    let mut face = Face::new();
    face.pick(cell(&slot));
    let mut steps = Vec::new();
    for direction in [1, 1, 1, -1, -1, -1, -1] {
        slot.nudge(&mut face, direction, false, DEFAULT_BPM, &slot.clone());
        steps.push((stored(&slot), shown(&slot)));
    }
    assert_eq!(steps, [(3, 3.0), (0, 4.0), (0, 4.0), (3, 3.0), (2, 2.0), (1, 1.0), (1, 1.0)], "wanted each nudge to move one slot, the top stored as the last slot, and neither end passed");
}

#[test]
fn a_nudge_down_from_a_held_slot_steps_from_the_slot_shown() {
    let mut slot = row(set(Division::Bar, Division::Quarter, 6));
    let mut face = Face::new();
    face.pick(cell(&slot));
    slot.nudge(&mut face, -1, false, DEFAULT_BPM, &slot.clone());
    assert_eq!((stored(&slot), shown(&slot)), (3, 3.0), "wanted a nudge down from slot 6 of four, shown as 4, to land on slot 3");
}

#[test]
fn a_drag_lands_on_whole_slots_between_the_first_and_the_last() {
    let mut slot = row(set(Division::Bar, Division::Sixteenth, 5));
    let mut face = Face::new();
    let (x, y) = centre(slot.automated_rect(BAND, POSITION, View::default()).expect("wanted the POSITION cell on the face"));
    slot.down(&mut face, x, y, DEFAULT_BPM, &slot.clone());
    let mut seen = Vec::new();
    for lift in 0..SPAN as i32 {
        slot.moved(&mut face, x, y - lift);
        seen.push((stored(&slot), shown(&slot)));
    }
    slot.moved(&mut face, x, y - FAR);
    let top = (stored(&slot), shown(&slot));
    slot.moved(&mut face, x, y + FAR);
    let bottom = (stored(&slot), shown(&slot));
    slot.up(&mut face, x, y + FAR);
    assert!(seen.iter().all(|(stored, shown)| shown.fract() == 0.0 && (1.0..=16.0).contains(shown) && (*stored == 0) == (*shown == 16.0)), "wanted every stop of the drag on a whole slot from 1 to 16, the sixteenth stored as the last, got {seen:?}");
    assert!(seen.windows(2).all(|pair| pair[1].1 >= pair[0].1) && seen.iter().any(|(_, shown)| *shown > 5.0), "wanted the slot to rise as the drag does, got {seen:?}");
    assert_eq!((top, bottom), ((0, 16.0), (1, 1.0)), "wanted a drag far up on the last slot and far down on slot 1");
}

#[test]
fn a_lane_spells_slots_one_to_fifteen_and_its_top_is_the_last_slot() {
    let wide = set(Division::Bars2, Division::Sixteenth, 0);
    for slot in 1..=LANE_SLOTS {
        assert_eq!(laned(wide, lane_travel(slot)).position, slot, "wanted the lane at {slot} to seat slot {slot}");
    }
    assert_eq!(laned(set(Division::Bars2, Division::Sixteenth, 7), 1.0).position, 0, "wanted the lane's top to seat the last slot");
    assert_eq!(laned(wide, lane_travel(3) + 0.02).position, 3, "wanted a lane between two slots rounded to the nearer");
    let slot = row(wide);
    let spelled: Vec<String> = [1, 8, 15, 16].into_iter().map(|at| slot.spelling(BAND, POSITION, lane_travel(at)).unwrap_or_default()).collect();
    assert_eq!(spelled, ["1", "8", "15", "16"], "wanted the lane spelled in whole numbers from 1 to 16");
}

#[test]
fn a_lane_slot_is_held_to_the_slots_there_are() {
    let four = laned(set(Division::Bar, Division::Quarter, 0), lane_travel(9));
    assert_eq!((four.position, four.slot()), (9, 4), "wanted a lane on slot 9 of four to play the last slot");
    let input = ramp(8.0);
    assert!(Deck::new(four).play(&input) == Deck::new(Repeat::DEFAULT).play(&input), "wanted the lane's slot 9 of four heard as the last slot");
    assert_eq!(laned(set(Division::Bar, Division::Quarter, 0), lane_travel(2)).slot(), 2, "wanted a lane on slot 2 of four to play slot 2");
}

#[test]
fn a_lane_reads_the_stored_slot_without_changing_it() {
    let read = |position: usize| row(set(Division::Bars2, Division::Sixteenth, position)).params.travel_of(BAND, POSITION).expect("wanted POSITION to read as a lane's travel");
    assert_eq!(read(0), 1.0, "wanted the last slot read at the lane's top");
    for slot in [1, 4, 15] {
        assert!((read(slot) - lane_travel(slot)).abs() < 1e-12, "wanted slot {slot} read where the lane spells {slot}, got travel {}", read(slot));
    }
    assert!((read(20) - lane_travel(LANE_SLOTS)).abs() < 1e-12, "wanted slot 20, past what a lane spells, read as 15, the highest slot a lane reaches, got travel {}", read(20));
    let slot = row(set(Division::Bars2, Division::Sixteenth, 20));
    let _ = (slot.params.travel_of(BAND, POSITION), slot.spelling(BAND, POSITION, 0.5), slot.setting_of(cell(&slot)), slot.automated_rect(BAND, POSITION, View::default()));
    assert_eq!((stored(&slot), repeat_of(&slot).slot()), (20, 20), "wanted the stored slot and the slot played left at 20 by every reading of the lane and the cell");
}

#[test]
fn every_other_cell_keeps_the_ends_its_own_lane_has() {
    let mut odd = Vec::new();
    for kind in Kind::ALL {
        let rest = Slot::new(kind);
        for index in 0..SPAN {
            let Some((band, name)) = rest.armable(index) else {
                continue;
            };
            if (kind, band, name) == (Kind::Repeat, BAND, POSITION) {
                continue;
            }
            for (end, value) in [(1.0, WILD), (0.0, -WILD)] {
                let (mut by_cell, mut by_lane) = (rest, rest);
                by_cell.assign(band, name, value);
                by_lane.params.set_travel(band, name, end);
                let (cell, lane) = (by_cell.setting_of(index).map(|(_, _, value)| value), by_lane.setting_of(index).map(|(_, _, value)| value));
                if cell != lane {
                    odd.push(format!("{} {band} {name}: a value of {value:e} set on the cell gives {cell:?}, its lane at {end} gives {lane:?}", kind.label()));
                }
            }
        }
    }
    assert!(odd.is_empty(), "wanted every cell but Repeat's POSITION held to the ends of its own scale, the same ends its lane travels between, got {odd:#?}");
}
